//! `AnimClass::AI`: the per-frame visit with its gates, frame timing and
//! rate, damage and Ares weapon detonation, MakeInfantry, Start, Middle,
//! loop boundaries and the switch to the `Next=` type.

use super::spawn::{anim_random_rate, effective_bounds};
use super::{
    AnimConstructorInput, AnimDrawRuntime, AnimId, AnimObject, AnimOccupationOperation, AnimRemap,
    AnimSpawnError, AnimWorldCoord, TRAILER_DRAW_FLAGS,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::overlay_types::TiberiumImageError;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimFollowUp;
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::flaming_guy::anim_flaming_guy_ai;
use crate::sim::anim_class::kratos_damage::kratos_anim_damage_pre_update;
use crate::sim::anim_class::lifecycle::anim_absolute_coord;
use crate::sim::anim_class::lifecycle::destroy_anim;
use crate::sim::anim_class::spawn::anim_cell_overlay_fields;
use crate::sim::anim_class::spawn::anim_cell_tiberium_value;
use crate::sim::anim_class::spawn::effect_anim_constructor;
use crate::sim::anim_class::spawn::spawn_anim_at_world_with_constructor;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::retain_anim_cell_light;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::overlay_mark_host::RuntimeOverlayError;
use crate::sim::particles::gas::spawn_gas_particle;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectKind;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::civilian_side_house;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::place_smudge_request;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::native_x87::{NativeF64Bits, X87Chop53};

enum VisitAction<'a> {
    None,
    CreateUnitAndFinish,
    Destroy,
    MakeInfantry,
    Next(&'a str),
}

/// The facing a `MakeInfantry=` anim's infantryman is Unlimbo'd with
/// (`PUSH 0x60`, `0x00424A23`).
const MAKE_INFANTRY_UNLIMBO_FACING: u8 = 0x60;

/// The fields `Simulation::visit_anim`'s prefix and gates read, copied in one
/// lookup of the anim.
#[derive(Clone, Copy)]
struct AnimGates {
    /// The stored Location (`+0x9C`), owner-relative on an attached anim.
    location: AnimWorldCoord,
    bouncing: bool,
    inactive: bool,
    first_ai_guard: bool,
    delay_remaining: i32,
    /// Paused (`+0x19E`) or Temporal-paused (`+0x11A`).
    paused: bool,
    rate_reload: u16,
    frame_timer: CdTimer,
    /// Phobos `FiringAnim_Weapon` non-null: the anim is tracked by the
    /// `0x423B95` firing-anim update.
    firing_anim_tracked: bool,
}

impl AnimGates {
    fn of(anim: &AnimObject) -> Self {
        Self {
            location: anim.world_coord,
            bouncing: anim.bounce.is_some(),
            inactive: anim.runtime.inactive,
            first_ai_guard: anim.runtime.first_ai_guard,
            delay_remaining: anim.runtime.delay_remaining,
            paused: anim.runtime.paused || anim.runtime.temporal_paused,
            rate_reload: anim.runtime.rate_reload,
            frame_timer: anim.runtime.frame_timer,
            firing_anim_tracked: anim.firing_anim.is_some(),
        }
    }
}

/// Result of the animation's damage step: whether the original would skip the
/// `0x42464C` `ObjectAlive` check (`SkipDamage = 0x42465D` in Phobos
/// `AnimClass_AI_Damage`) before `Middle` and the boundary tail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AnimDamageStep {
    skip_object_alive_check: bool,
}

impl AnimDamageStep {
    fn resume_at_continue() -> Self {
        Self {
            skip_object_alive_check: false,
        }
    }

    fn skip_to_middle() -> Self {
        Self {
            skip_object_alive_check: true,
        }
    }
}

impl Simulation {
    pub fn visit_anim(
        &mut self,
        id: AnimId,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), RuntimeOverlayError> {
        // One read serves the visit's prefix and gates: most visits end at a
        // gate, and each step that may write the anim re-reads it (VERA-only,
        // results unchanged).
        let Some(anim) = self.anim(id) else {
            return Ok(());
        };
        let mut type_id = anim.type_id;
        let is_presentation = anim.is_presentation();
        let mut gates = AnimGates::of(anim);
        // Borrowed from the rules, not the world: the visit below mutates the
        // world while it reads the type. Found by the type id's handle, not
        // its name (VERA-only, same config).
        let Some(mut config_handle) = self.interner.anim_type_config_handle(type_id, rules) else {
            destroy_anim(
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
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                id,
                rules,
            );
            return Ok(());
        };
        let mut config = rules.art().anim_config(config_handle);

        // Kratos `AnimClass_Update` hook (0x423AC0) runs `AnimStatus::OnUpdate`
        // at the very entry of Anim AI, before every gate below. Only types
        // whose frame/landing hook can act need its timers and creator latch.
        let kratos_takeover =
            rules.kratos() && rules.combat_damage.allow_anim_damage_take_over_by_kratos;
        let kratos_damage_candidate = kratos_takeover && config.kratos_anim_damage_candidate();
        if kratos_damage_candidate {
            kratos_anim_damage_pre_update(
                &self.substrate.entities,
                &mut self.substrate.anims,
                &self.session,
                id,
                config,
            );
        }

        // Fast path for plain presentation local animations (muzzle flashes,
        // impact puffs, trails) that have no world-affecting hooks.
        if is_presentation
            && super::is_local_anim_id(id)
            && !(rules.ares() && !config.alpha_image.is_empty())
            && !config.is_flaming_guy
            && !gates.firing_anim_tracked
            && !config.hide_if_no_ore
            && config.make_infantry == -1
            && !gates.bouncing
            && config.trailer_anim.is_none()
            && !config.is_veins
            && !config.is_animated_tiberium
            && !self.interner.is_drop_zone_anim(config_handle, rules)
            && !kratos_damage_candidate
        {
            if gates.inactive {
                if !super::lifecycle::try_destroy_presentation_anim(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.sound_events,
                    self.map.resolved_terrain.as_ref(),
                    id,
                    rules,
                    false,
                ) {
                    destroy_anim(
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
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.expiry_listeners,
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &self.power_states,
                        &mut self.alpha_shapes,
                        id,
                        rules,
                    );
                }
                return Ok(());
            }
            if gates.first_ai_guard {
                if let Some(anim) = self.substrate.anims.get_mut(id) {
                    anim.runtime.first_ai_guard = false;
                }
                return Ok(());
            }
            if gates.delay_remaining == 0 {
                let current_frame = self.session.binary_frame() as i32;
                let waits = gates.paused
                    || gates.rate_reload == 0
                    || !gates.frame_timer.expired(current_frame);
                if waits {
                    return Ok(());
                }
                let Some(anim) = self.substrate.anims.get_mut(id) else {
                    return Ok(());
                };
                let next_frame = anim
                    .runtime
                    .current_frame
                    .wrapping_add(anim.runtime.frame_step);
                if !deals_frame_damage(config, anim) && !is_middle_frame(config, next_frame) {
                    anim.runtime
                        .frame_timer
                        .start(current_frame, i32::from(anim.runtime.rate_reload));
                    anim.runtime.current_frame = next_frame;
                    match advance_anim_boundary(anim, config) {
                        AnimBoundary::Continue | AnimBoundary::Bounce => return Ok(()),
                        AnimBoundary::Loop if config.random_loop_delay.is_none() => {
                            return Ok(());
                        }
                        AnimBoundary::Complete if config.next.is_none() => {
                            if !super::lifecycle::try_destroy_presentation_anim(
                                &mut self.substrate,
                                &self.interner,
                                &mut self.sound_events,
                                self.map.resolved_terrain.as_ref(),
                                id,
                                rules,
                                true,
                            ) {
                                if let Some(anim) = self.substrate.anims.get_mut(id) {
                                    anim.completed = true;
                                }
                                destroy_anim(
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
                                    &mut self.lifecycle_test_events,
                                    &mut self.sound_events,
                                    &mut self.projectiles,
                                    &mut self.waves,
                                    &mut self.expiry_listeners,
                                    &mut self.map.resolved_terrain,
                                    &self.map.shared_cell_dummy,
                                    &mut self.map.overlay_grid,
                                    &mut self.map.smudge_grid,
                                    &mut self.dirty_cells,
                                    &self.power_states,
                                    &mut self.alpha_shapes,
                                    id,
                                    rules,
                                );
                            }
                            return Ok(());
                        }
                        AnimBoundary::Loop => {
                            if let Some((low, high)) = config.random_loop_delay {
                                let delay = self.scenario_rng.next_range_i32_inclusive(low, high);
                                if let Some(anim) = self.substrate.anims.get_mut(id) {
                                    anim.runtime.delay_remaining = delay;
                                }
                            }
                            return Ok(());
                        }
                        AnimBoundary::Complete => {
                            if let Some(next) = config.next.as_deref() {
                                switch_anim_type(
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
                                    &mut self.lifecycle_test_events,
                                    &mut self.sound_events,
                                    &mut self.projectiles,
                                    &mut self.waves,
                                    &mut self.expiry_listeners,
                                    &mut self.map.resolved_terrain,
                                    &self.map.shared_cell_dummy,
                                    &mut self.map.overlay_grid,
                                    &mut self.map.smudge_grid,
                                    &mut self.dirty_cells,
                                    &self.power_states,
                                    &mut self.alpha_shapes,
                                    id,
                                    next,
                                    rules,
                                    overlay_registry,
                                    Some(&self.houses),
                                );
                            }
                            return Ok(());
                        }
                    }
                }
            }
        }

        // Ares `AnimClass_Update_AlphaLight` (hook `0x00423B0B`,
        // `Ares.dll 100476C0`) moves a glow before the flaming-guy test; a
        // flaming guy's moves at the head of its ObjectClass::AI
        // (`anim_flaming_guy_ai`).
        if rules.ares() && !config.is_flaming_guy && !config.alpha_image.is_empty() {
            self.update_alpha_shape(id, ObjectKind::Anim, rules);
        }
        //423B17/423B1E precede the ordinary first-AI, delay and timer gates.
        if config.is_flaming_guy {
            anim_flaming_guy_ai(
                self.playfield_bounds(),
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
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                id,
                &config,
                rules,
                overlay_registry,
            );
            let Some(reread) = self.anim(id).map(AnimGates::of) else {
                return Ok(());
            };
            gates = reread;
        }
        // Phobos `AnimClass_AI_Early` (`0x423B95`, `Ext/Anim/Hooks.cpp:14-34`):
        // before the HideIfNoOre rewrite, an anim whose firing weapon set
        // `Anim.Update=` follows its owner's facing and muzzle. The type may
        // change, so the config and the stored Location are re-read here for
        // the rest of the visit, as native reads `pThis->Type` and
        // `GetCell()` afresh after the hook.
        if gates.firing_anim_tracked {
            if let Some(new_type) = super::firing_anim::update_as_firing_anim(
                &self.substrate.entities,
                &mut self.substrate.anims,
                &mut self.interner,
                &self.session,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                id,
                rules,
            ) {
                type_id = new_type;
                if let Some(handle) = self.interner.anim_type_config_handle(type_id, rules) {
                    config_handle = handle;
                    config = rules.art().anim_config(config_handle);
                }
                // A firing-anim type switch may change the type's Layer and
                // Layer.UseObjectLayer answer. Unattached anims update only
                // when the resolved layer differs; attached anim layers
                // refresh only through the Phobos Jumpjet/Fly HasParachute
                // DisplayClass::Submit wrapper.
                refresh_anim_display_after_type_switch(
                    &mut self.substrate,
                    &self.interner,
                    self.map.resolved_terrain.as_ref(),
                    id,
                    rules,
                );
            }
            let Some(reread) = self.anim(id).map(AnimGates::of) else {
                return Ok(());
            };
            gates = reread;
        }
        // HideIfNoOre and the MakeInfantry mark read the stored Location
        // (`+0x9C`, `0x00423BD6..0x00423BFD`), not GetCoords: an owner-attached
        // anim stores an owner-relative delta there.
        let location = gates.location;

        // `AnimClass::AI @ 0x00423AC0`, before the MakeInfantry `vtable+0xF0`
        // call, the bounce-landing block, and the trailer block: with
        // `AnimType+0x359 HideIfNoOre`, `AnimClass+0x19D` is rewritten every
        // tick from its Location's cell — hidden when
        // `CellClass::Get_Tiberium_Value @ 0x00485020` is zero, visible
        // otherwise. Only drawing is suppressed; the AI keeps running.
        // Registry-less callers (fixtures) keep the current flag.
        if config.hide_if_no_ore
            && let Some(overlay_registry) = overlay_registry
        {
            let value = anim_cell_tiberium_value(
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                location,
                rules,
                overlay_registry,
            )?;
            // Phobos' `AnimClass_AI_Early @ 0x423B95` replacement keeps the
            // same gate and compares instead: `GetContainedTiberiumValue() <=
            // abs(HideIfNoOre.Threshold)`. A game with Phobos off keeps the
            // stock equality, so retail data still hides only at zero.
            // `wrapping_abs` keeps the native two's-complement result for
            // INT_MIN, where C++'s `abs` overflows.
            let hidden = if rules.phobos() {
                value <= config.hide_if_no_ore_threshold.wrapping_abs()
            } else {
                value == 0
            };
            self.substrate.set_anim_hidden(id, hidden);
        }

        // AnimClass::AI performs this before its first-AI, inactive, delay,
        // visibility, and frame-timer gates. Repeated visits OR the same raw
        // bit; there is deliberately no contributor count.
        if config.make_infantry != -1 {
            Self::apply_make_infantry_raw_occupation(
                &mut self.substrate,
                &self.map.resolved_terrain,
                location,
                AnimOccupationOperation::Mark,
            );
        }
        // `AnimClass::AI 0x00423C24`: a bouncing chunk flies its body before
        // the trailer and the first-AI guard; touching down ends it.
        if gates.bouncing {
            if self.anim_bounce_step(id, &config, rules, overlay_registry, frame_effects)? {
                return Ok(());
            }
            let Some(reread) = self.anim(id).map(AnimGates::of) else {
                return Ok(());
            };
            gates = reread;
        }

        // AnimAI4242A6/4242B0 gates only this producer on ObjectAlive and
        // inactive. Bounce above still runs before the retirement gate.
        // The cadence test reads nothing of the anim, so it is asked before
        // the delete queue (VERA-only, same answer).
        if let Some(trailer_name) = config.trailer_anim.as_deref()
            && !gates.inactive
            && trailer_cadence_matches(
                u64::from(self.session.binary_frame()),
                config.trailer_seperation,
                rules.ares(),
            )
            && (super::is_local_anim_id(id) || !self.substrate.pending_delete.contains_object(&id))
            && rules.art().anim_runtime_config(trailer_name).is_some()
        {
            // The trailer spawns at GetCoords after the body moved the anim.
            let Some(world_coord) = anim_absolute_coord(
                &self.substrate.entities,
                &self.substrate.anims,
                self.map.resolved_terrain.as_ref(),
                id,
            ) else {
                return Ok(());
            };
            // Interned here, at the emission, not when the config is read:
            // this can be the name's first use, and interned ids are saved
            // and hashed in the order of their first use. The config holds
            // `TrailerAnim=` as a name, so the gate above probes the art by
            // it, uppercased on the stack.
            let trailer_type = self.interner.intern(trailer_name);
            let descriptor = AnimClassSpawnDescriptor {
                type_name: trailer_type,
                rx: 0,
                ry: 0,
                sub_x: crate::util::fixed_math::SIM_ZERO,
                sub_y: crate::util::fixed_math::SIM_ZERO,
                z: 0,
                delay: 1,
                loop_count: 1,
                draw_flags: TRAILER_DRAW_FLAGS,
                z_adjust: 0,
                reverse: false,
                use_cell_drawer: false,
                terrain_attached: false,
                draw_runtime: AnimDrawRuntime::default(),
                owner: None,
            };
            // The strict binder binds the parent's whole `TrailerAnim=`
            // closure; the tolerant one stops on a malformed image header, so
            // a mod's trailer can be unbindable here. It is then not spawned.
            let constructor =
                effect_anim_constructor(&self.interner, &self.effect_anims, rules, trailer_type);
            // Kratos hook 0x4242E1 copies the parent anim's Owner onto the
            // trailer it constructs.
            let kratos_owner = if rules.kratos() {
                self.anim(id).and_then(|anim| anim.owner_house)
            } else {
                None
            };
            match spawn_anim_at_world_with_constructor(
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
                descriptor,
                world_coord,
                constructor,
                Some(&self.houses),
            ) {
                Ok(spawned) => {
                    if let Some(house) = kratos_owner {
                        self.substrate.set_anim_owner_house(spawned, house);
                    }
                }
                Err(error) => log::warn!("trailer animation not spawned: {error}"),
            }
            let Some(reread) = self.anim(id).map(AnimGates::of) else {
                return Ok(());
            };
            gates = reread;
        }

        //AnimAI424322..42435F: a DropZone marker ends over the first ground
        //Building at its current GetCoords, before first-AI/delay/timer gates.
        //NoEffects does not gate this test; a deck-only Building does not end it.
        //The type compare is by config handle: the same answer as the names'
        //case-insensitive compare for this type, which has a config.
        if self.interner.is_drop_zone_anim(config_handle, rules)
            && anim_absolute_coord(
                &self.substrate.entities,
                &self.substrate.anims,
                self.map.resolved_terrain.as_ref(),
                id,
            )
            .is_some_and(|world| {
                Self::map_coord_cell(&self.map.resolved_terrain, world.x, world.y)
                    .and_then(|(x, y)| {
                        self.substrate.occupancy.first_building_on_layer(
                            x,
                            y,
                            crate::sim::movement::locomotor::MovementLayer::Ground,
                        )
                    })
                    .is_some()
            })
        {
            if let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.runtime.inactive = true; //424358 writes+19B before UnInit.
                gates.inactive = true;
            }
        }

        // AnimAI42435F rereads after prefix callbacks. All inactive writers
        // share this retirement; a Bouncer may already have landed/retired.
        if gates.inactive {
            destroy_anim(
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
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                id,
                rules,
            );
            return Ok(());
        }
        if gates.first_ai_guard {
            if let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.runtime.first_ai_guard = false;
            }
            return Ok(());
        }

        // `AnimClass::AI @ 0x00423AC0` delay countdown: the visit that takes it
        // to zero calls `AnimClass::Start @ 0x00424CE0` (call site `0x004243A1`)
        // and returns. The field also holds the `RandomLoopDelay=` pause, so a
        // looping anim restarts, and replays its start sound, after each pause.
        // `0x00424386..0x00424399` tests `!= 0` and decrements, so a negative
        // pause counts on down and holds the anim.
        if gates.delay_remaining != 0 {
            let Some(anim) = self.substrate.anims.get_mut(id) else {
                return Ok(());
            };
            anim.runtime.delay_remaining = anim.runtime.delay_remaining.wrapping_sub(1);
            if anim.runtime.delay_remaining == 0 {
                anim_start(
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
                    self.session.binary_frame(),
                    id,
                    &config,
                    rules,
                    overlay_registry,
                    Some(&self.houses),
                );
            }
            return Ok(());
        }

        let current_frame = self.session.binary_frame() as i32;
        //42449B: power pause follows first-AI/delay gates and precedes timer advance;
        //4244A9: the Temporal erase pause (+11A) right after it.
        let waits =
            gates.paused || gates.rate_reload == 0 || !gates.frame_timer.expired(current_frame);
        // VERA-only, results unchanged: the retirement test below and this
        // wait both end the visit with nothing written, and only the
        // animated-Tiberium compare stands between them. A waiting anim of
        // any other type leaves here, before the delete queue is asked.
        if waits && !config.is_animated_tiberium {
            return Ok(());
        }
        // AnimAI4243AE..4243B6 checks Object+90 after first-AI/delay.
        // FlamingGuyAI can retire this receiver before the ordinary tail.
        if !super::is_local_anim_id(id) && self.substrate.pending_delete.contains_object(&id) {
            return Ok(());
        }
        // Phobos `AnimExt::VeinAttackAI` (hook 0x4243BC): an `IsVeins=`
        // animation owns its cell's veinhole attack, not CellAnim identity.
        if config.is_veins {
            let Some(location) = anim_absolute_coord(
                &self.substrate.entities,
                &self.substrate.anims,
                self.map.resolved_terrain.as_ref(),
                id,
            ) else {
                return Ok(());
            };
            let plan = crate::sim::veinhole::plan_anim_attack(
                &self.map,
                &self.substrate,
                &mut self.interner,
                &self.session,
                rules,
                location,
            );
            if let Some(warhead) = plan.warhead {
                let registry = rules.overlay_registry();
                for target_id in plan.targets {
                    let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                        target_id,
                        plan.damage,
                        0,
                        crate::sim::combat::RAD_NO_ATTACKER,
                        None,
                        warhead,
                        crate::sim::combat::ReceiverCallFlags {
                            ignore_defenses: false,
                            arg6: false,
                        },
                    );
                    self.commit_direct_damage_receiver(rules, Some(registry), event, frame_effects);
                }
            }
            if !plan.keep_alive {
                // `AnimClass::Limbo` clears the cell flag when the vein attack
                // stops being valid, after this frame's damage loop.
                self.terrain_objects.detach_vein_anim(plan.cell);
                if let Some(anim) = self.substrate.anims.get_mut(id) {
                    anim.runtime.inactive = true;
                }
                return Ok(());
            }
        }
        // AnimAI4243BC..424427: compare the exact CellAnim type at virtual
        // GetCoords minus384 in XY. A mismatch writes inactive but falls
        // through this visit's frame/damage work; retirement is next visit.
        if config.is_animated_tiberium {
            let Some(mut location) = anim_absolute_coord(
                &self.substrate.entities,
                &self.substrate.anims,
                self.map.resolved_terrain.as_ref(),
                id,
            ) else {
                return Ok(());
            };
            location.x = location.x.wrapping_sub(384);
            location.y = location.y.wrapping_sub(384);
            let (overlay, _) = anim_cell_overlay_fields(
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                location,
            );
            let matches = if let Some(overlay) = overlay {
                let registry = overlay_registry.unwrap_or_else(|| rules.overlay_registry());
                registry
                    .flags(overlay)
                    .ok_or(TiberiumImageError::MissingOverlay(i32::from(overlay)))?
                    .cell_anim
                    .as_deref()
                    // The overlay type holds its CellAnim= as a name, not an
                    // AnimType handle; the compare allocates nothing.
                    .is_some_and(|name| name.eq_ignore_ascii_case(self.interner.resolve(type_id)))
            } else {
                false
            };
            if !matches && let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.runtime.inactive = true;
            }
        }
        let mut action = VisitAction::None;
        let mut random_loop_delay = None;
        if waits {
            return Ok(());
        }
        let Some(anim) = self.substrate.anims.get_mut(id) else {
            return Ok(());
        };
        anim.runtime
            .frame_timer
            .start(current_frame, i32::from(anim.runtime.rate_reload));
        anim.runtime.current_frame = anim
            .runtime
            .current_frame
            .wrapping_add(anim.runtime.frame_step);
        // VERA-only, results unchanged: the damage step and Middle are the
        // only callbacks between this commit and the boundary tail. A visit
        // with neither reaches the tail on the anim it already holds. One
        // with either reads the anim again after each, as a callback may
        // have retired it.
        let boundary = if !kratos_damage_candidate
            && !deals_frame_damage(config, anim)
            && !reaches_middle(config, anim)
        {
            advance_anim_boundary(anim, config)
        } else {
            let mut skip_object_alive_check = false;
            if kratos_damage_candidate {
                // Kratos 0x424513 hook: `Explosion_Damage()` replaces stock
                // damage and the Ares Damage.Delay hook, then resumes at
                // 0x42464C (ObjectAlive check + Middle + boundary).
                self.kratos_anim_damage(
                    id,
                    config,
                    rules,
                    false,
                    false,
                    overlay_registry,
                    frame_effects,
                    None,
                );
            } else {
                let step =
                    self.anim_frame_damage(id, config, rules, overlay_registry, frame_effects);
                skip_object_alive_check = step.skip_object_alive_check;
            }
            // AnimAI42464C checks only ObjectAlive after receiver callbacks.
            // Ordinary Anim retirement queues retained storage; scalar deletion
            // removes it. Owner expiry's inactive byte is a later-visit gate.
            // Phobos's `SkipDamage = 0x42465D` jumps over that check straight
            // to the Middle path, so only the `Continue` outcome guards here.
            if !skip_object_alive_check
                && (self.anim(id).is_none() || self.substrate.pending_delete.contains_object(&id))
            {
                return Ok(());
            }
            let middle = self
                .anim(id)
                .is_some_and(|anim| reaches_middle(config, anim));
            if middle {
                anim_middle(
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
                    self.session.binary_frame(),
                    id,
                    config,
                    rules,
                    overlay_registry,
                    Some(&self.houses),
                );
            }
            let Some(anim) = self.substrate.anims.get_mut(id) else {
                return Ok(());
            };
            advance_anim_boundary(anim, config)
        };
        match boundary {
            AnimBoundary::Continue | AnimBoundary::Bounce => return Ok(()),
            AnimBoundary::Loop => {
                random_loop_delay = config.random_loop_delay;
            }
            AnimBoundary::Complete => {
                action = if let Some(next) = config.next.as_deref() {
                    VisitAction::Next(next)
                } else if rules.phobos() && config.phobos_create_unit_type.is_some() {
                    VisitAction::CreateUnitAndFinish
                } else if config.make_infantry != -1 {
                    VisitAction::MakeInfantry
                } else {
                    VisitAction::Destroy
                };
            }
        }

        // `0x004247B1..0x004247E5`: unless both bounds are 0, Random_Ranged
        // (`0x0065C7E0`) on the Scenario stream draws the signed pause; equal
        // bounds draw nothing.
        if let Some((low, high)) = random_loop_delay {
            let delay = self.scenario_rng.next_range_i32_inclusive(low, high);
            if let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.runtime.delay_remaining = delay;
            }
        }
        if matches!(action, VisitAction::CreateUnitAndFinish) {
            self.anim_create_unit_phobos(id, &config, rules, overlay_registry, frame_effects);
            action = if config.make_infantry != -1 {
                VisitAction::MakeInfantry
            } else {
                VisitAction::Destroy
            };
        }
        match action {
            VisitAction::None | VisitAction::CreateUnitAndFinish => {}
            VisitAction::Destroy => {
                if let Some(anim) = self.substrate.anims.get_mut(id) {
                    anim.completed = true;
                }
                destroy_anim(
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
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.expiry_listeners,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &self.power_states,
                    &mut self.alpha_shapes,
                    id,
                    rules,
                );
            }
            VisitAction::MakeInfantry => {
                if self.anim_make_infantry(
                    id,
                    config.make_infantry,
                    rules,
                    overlay_registry,
                    frame_effects,
                ) {
                    if let Some(anim) = self.substrate.anims.get_mut(id) {
                        anim.completed = true;
                    }
                    destroy_anim(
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
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.expiry_listeners,
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &self.power_states,
                        &mut self.alpha_shapes,
                        id,
                        rules,
                    );
                }
            }
            VisitAction::Next(next) => {
                switch_anim_type(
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
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.expiry_listeners,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &self.power_states,
                    &mut self.alpha_shapes,
                    id,
                    next,
                    rules,
                    overlay_registry,
                    Some(&self.houses),
                );
            }
        }
        Ok(())
    }

    /// Phobos `AnimClass_AI_Damage` (`Ext/Anim/Hooks.cpp:36..157`): installed
    /// at `0x42453E` after removing Ares's `0x424538` hook; `SkipDamage =
    /// 0x42465D`, `Continue = 0x42464C`. `Damage=` is rounded (not truncated)
    /// and `Damage.Delay=` counts animation frames. `IsInert` is checked before
    /// any accumulator write. With `Damage.DealtByInvoker=yes` (type override
    /// or global), damage passes the stored invoker and its cached house and
    /// `Damage.ApplyFirepowerMult` scales the result (only inside that branch,
    /// refreshing `FirepowerMult` on the first damage frame).
    fn anim_frame_damage_phobos(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> AnimDamageStep {
        let (
            type_id,
            terrain_owner,
            current_frame,
            invoker_slot,
            invoker_house_slot,
            owner_house_slot,
            owner_entity,
            owner_terrain,
            building_anim,
            parent_building,
            accumulator_bits,
            firepower_bits,
        ) = {
            let Some(anim) = self.anim(id) else {
                return AnimDamageStep::skip_to_middle();
            };
            // Phobos checks IsInert before the accumulator update.
            if anim.no_effects {
                return AnimDamageStep::skip_to_middle();
            }
            (
                anim.type_id,
                anim.owner_terrain.is_some(),
                anim.runtime.current_frame,
                anim.invoker,
                anim.invoker_house,
                anim.owner_house,
                anim.owner_entity,
                anim.owner_terrain,
                anim.building_anim,
                anim.building_slot().map(|(building, _)| building),
                anim.damage_accumulator,
                anim.phobos_firepower_mult,
            )
        };
        let delay = config.phobos_damage_delay;
        let first_damage = current_frame == delay.wrapping_sub(1).max(1);
        let damage = f64::from_bits(config.damage.bits());
        let multiplier = if terrain_owner { 5 } else { 1 };
        let mut accumulator = f64::from_bits(accumulator_bits.bits());
        let store_accumulator = |sim: &mut Self, value: f64| {
            let bits = canonical_f64_bits(value);
            if let Some(anim) = sim.substrate.anims.get_mut(id) {
                anim.damage_accumulator = NativeF64Bits::from_bits(bits);
            }
        };
        let mut applied;
        if config.phobos_damage_apply_once_per_loop {
            // No accumulator update in this branch, including on skipped
            // loops.
            if !first_damage {
                return AnimDamageStep::skip_to_middle();
            }
            applied = phobos_round_i32(damage).wrapping_mul(multiplier);
        } else if delay <= 0 || damage < 1.0 {
            let total = f64::from(multiplier) * damage + accumulator;
            if total >= 1.0 {
                let rounded = phobos_round_i32(total);
                accumulator = total - f64::from(rounded);
                applied = rounded;
                store_accumulator(self, accumulator);
            } else {
                store_accumulator(self, total);
                return AnimDamageStep::skip_to_middle();
            }
        } else {
            accumulator += 1.0;
            if accumulator < f64::from(delay) {
                store_accumulator(self, accumulator);
                return AnimDamageStep::skip_to_middle();
            }
            applied = phobos_round_i32(damage).wrapping_mul(multiplier);
            store_accumulator(self, 0.0);
        }
        if applied <= 0 {
            return AnimDamageStep::skip_to_middle();
        }
        let dealt_by_invoker = config
            .phobos_damage_dealt_by_invoker
            .unwrap_or(rules.combat_damage.anim_damage_dealt_by_invoker);
        let apply_firepower = config
            .phobos_damage_apply_firepower_mult
            .unwrap_or(rules.combat_damage.anim_damage_apply_firepower_mult);
        let mut invoker = None;
        let mut owner_house = owner_house_slot;
        let mut firepower = f64::from_bits(firepower_bits.bits());
        if dealt_by_invoker {
            invoker = invoker_slot.filter(|id| self.substrate.entities.get(*id).is_some());
            if invoker.is_none() {
                if let Some(owner) =
                    owner_entity.filter(|id| self.substrate.entities.get(*id).is_some())
                {
                    invoker = Some(owner);
                } else if building_anim {
                    invoker =
                        parent_building.filter(|id| self.substrate.entities.get(*id).is_some());
                }
            }
            if invoker_house_slot.is_some() {
                owner_house = invoker_house_slot;
            }
            if let Some(inv) = invoker {
                if invoker_house_slot.is_none() {
                    owner_house = self
                        .substrate
                        .entities
                        .get(inv)
                        .map(|entity| entity.owner());
                }
                if first_damage
                    && apply_firepower
                    && let Some(entity) = self.substrate.entities.get(inv)
                {
                    let multiplier = crate::sim::combat::crit::current_firepower_multiplier(
                        &self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        rules,
                        entity,
                    );
                    firepower = multiplier;
                    let bits = canonical_f64_bits(multiplier);
                    if let Some(anim) = self.substrate.anims.get_mut(id) {
                        anim.phobos_firepower_mult = NativeF64Bits::from_bits(bits);
                    }
                }
            }
            if apply_firepower {
                applied = phobos_trunc_i32(f64::from(applied) * firepower);
            }
        }
        if owner_house.is_none() {
            if let Some(owner) =
                owner_entity.filter(|id| self.substrate.entities.get(*id).is_some())
            {
                owner_house = self
                    .substrate
                    .entities
                    .get(owner)
                    .map(|entity| entity.owner());
            } else if building_anim
                && let Some(building) =
                    parent_building.filter(|id| self.substrate.entities.get(*id).is_some())
            {
                owner_house = self
                    .substrate
                    .entities
                    .get(building)
                    .map(|entity| entity.owner());
            }
        }
        let Some(coord) = anim_absolute_coord(
            &self.substrate.entities,
            &self.substrate.anims,
            self.map.resolved_terrain.as_ref(),
            id,
        ) else {
            return AnimDamageStep::skip_to_middle();
        };
        if let Some(weapon_name) = config.phobos_weapon.as_deref() {
            if let Some(weapon) = rules.weapon(weapon_name) {
                let target = if let Some(owner) =
                    owner_entity.filter(|id| self.substrate.entities.get(*id).is_some())
                {
                    crate::sim::projectile::ProjectileTarget::Entity(owner)
                } else if let Some(terrain) = owner_terrain {
                    crate::sim::projectile::ProjectileTarget::Terrain(terrain)
                } else {
                    crate::sim::projectile::ProjectileTarget::None
                };
                phobos_anim_weapon_detonation(
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    id,
                    weapon,
                    applied,
                    crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z),
                    invoker.unwrap_or(crate::sim::combat::RAD_NO_ATTACKER),
                    owner_house,
                    target,
                    overlay_registry.is_some(),
                );
                self.apply_call_follow_ups(rules, effects);
            }
            // Phobos's Weapon FindOrAllocate path never falls back to the
            // animation's own Warhead. A name with no loaded WeaponType is the
            // blank allocated weapon (zero Damage, null Warhead/Projectile),
            // so it has no effect; `Weapon=none` parses to null and reaches
            // the Warhead branch above.
            return AnimDamageStep::resume_at_continue();
        }
        let fallback = if self.interner.resolve(type_id) == "INVISO" {
            Some(rules.bridge_warheads.c4_name.as_str())
        } else {
            rules.combat_damage.flame_damage2()
        };
        let resolved = config
            .warhead
            .as_deref()
            .and_then(|name| rules.warhead(name).map(|warhead| (name, warhead)))
            .or_else(|| {
                fallback.and_then(|name| rules.warhead(name).map(|warhead| (name, warhead)))
            });
        let Some((name, warhead)) = resolved else {
            return AnimDamageStep::skip_to_middle();
        };
        let warhead_ref = self.interner.intern(name);
        crate::sim::combat::world_receiver::apply_area_damage(
            self,
            rules,
            overlay_registry,
            crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z),
            applied,
            warhead,
            true,
            (
                invoker.unwrap_or(crate::sim::combat::RAD_NO_ATTACKER),
                owner_house,
                warhead_ref,
            ),
            effects,
        );
        AnimDamageStep::resume_at_continue()
    }

    /// AnimClass::AI424513..424647, after the stage/timer commit. Debit the
    /// retained fraction before GetCoords/AreaDamage can retire this emitter.
    /// The body adds no RNG request; receiver consequences keep their owners.
    fn anim_frame_damage(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> AnimDamageStep {
        let ares = rules.ares_form();
        {
            let Some(anim) = self.anim(id) else {
                return AnimDamageStep::resume_at_continue();
            };
            if !deals_frame_damage(config, anim) {
                return AnimDamageStep::resume_at_continue();
            }
        }
        if rules.phobos() {
            // Phobos's hook patches Ares's 0x424538 hook and runs at
            // 0x42453E, so it takes precedence whenever Phobos is on.
            return self.anim_frame_damage_phobos(id, config, rules, overlay_registry, effects);
        }
        let Some(anim) = self.anim(id) else {
            return AnimDamageStep::resume_at_continue();
        };
        let damage = f64::from_bits(config.damage.bits());
        // 0x00424538..0x0042455E: an owner whose WhatAmI is Terrain (0x24)
        // scales Damage by 5.0 (0x007E3568). A tree owner is kept in
        // `owner_terrain`, never in `owner_entity`.
        let terrain_owner = anim.owner_terrain.is_some();
        // Ares AnimClass_Update_DamageDelay1000B1AF..1000B1E7 passes the
        // animation's House, falling back to an attached Techno's owner.
        // Neither owner is an attacking object; keep RAD_NO_ATTACKER below.
        let source_house = if ares {
            anim.owner_house.or_else(|| {
                anim.owner_entity
                    .and_then(|owner| self.substrate.entities.get(owner))
                    .map(|owner| owner.owner())
            })
        } else {
            None
        };
        let no_effects = anim.no_effects;
        let type_id = anim.type_id;
        let accumulator = f64::from_bits(anim.damage_accumulator.bits());
        // Rust does not specify arithmetic NaN payloads across platforms.
        let store = |sim: &mut Self, value: f64| {
            let bits = if value.is_nan() {
                0x7ff8_0000_0000_0000
            } else {
                value.to_bits()
            };
            sim.substrate.anims.get_mut(id).unwrap().damage_accumulator =
                NativeF64Bits::from_bits(bits);
        };
        // Ares 3.0 AnimClass_Update_DamageDelay (1000AFE0, hook 0x424538,
        // resuming at 0x42464C or 0x42465D): with `Damage.Delay=` above zero
        // and `Damage=` at least 1, +0x188 counts frames and the whole Damage
        // (truncated, times 5 on a terrain owner) lands once the count reaches
        // the delay, which then restarts from zero. Otherwise the original
        // fraction accumulates. Its conversion (100772B0) truncates and gives
        // the integer indefinite out of range; a result below 1 or a
        // no-effects anim delivers nothing and keeps the count.
        let whole = if ares {
            let multiplier = if terrain_owner { 5 } else { 1 };
            let delay = config.ares_damage_delay;
            let delayed = delay >= 1 && !(damage < 1.0);
            let counted = if delayed {
                accumulator + 1.0
            } else {
                f64::from(multiplier) * damage + accumulator
            };
            store(self, counted);
            let short = if delayed {
                counted < f64::from(delay)
            } else {
                counted < 1.0
            };
            if short {
                return AnimDamageStep::resume_at_continue();
            }
            let whole = if delayed {
                ares_truncate(damage).wrapping_mul(multiplier)
            } else {
                ares_truncate(counted)
            };
            if whole < 1 || no_effects {
                return AnimDamageStep::resume_at_continue();
            }
            store(
                self,
                if delayed {
                    0.0
                } else {
                    counted - f64::from(whole)
                },
            );
            // Weapon= detonates a bullet of that weapon instead (0x42464C).
            if let Some(weapon) = config
                .ares_weapon
                .as_deref()
                .and_then(|name| rules.weapon(name))
            {
                anim_weapon_detonation(
                    &self.substrate.entities,
                    &self.substrate.anims,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    &self.map,
                    id,
                    weapon,
                    whole,
                    None,
                    crate::sim::combat::RAD_NO_ATTACKER,
                    None,
                    false,
                    overlay_registry.is_some(),
                );
                self.apply_call_follow_ups(rules, effects);
                return AnimDamageStep::resume_at_continue();
            }
            whole
        } else {
            let increment = if terrain_owner { damage * 5.0 } else { damage };
            let accumulated = accumulator + increment;
            store(self, accumulated);
            if !(accumulated >= 1.0) || no_effects {
                return AnimDamageStep::resume_at_continue();
            }
            //4245AC..4245D5 consumes Math7C5F00's low signed32 result, including
            // masked conversion/overflow, and subtracts that signed integer.
            let whole = X87Chop53::ftol_f64_low_masked(accumulated);
            store(self, accumulated - f64::from(whole));
            whole
        };
        //4245C3..424630 compares the own stored ID exactly, not Image.
        let warhead_name = if self.interner.resolve(type_id) == "INVISO" {
            Some(rules.bridge_warheads.c4_name.as_str())
        } else {
            rules.combat_damage.flame_damage2()
        };
        // Ares1000B179 first reads AnimType+330 (the existing art Warhead
        // reader); only a null pointer uses the stock INVISO/FlameDamage2
        // fallback.
        let warhead_name = if ares {
            config.warhead.as_deref().or(warhead_name)
        } else {
            warhead_name
        };
        let Some((name, warhead)) =
            warhead_name.and_then(|name| rules.warhead(name).map(|warhead| (name, warhead)))
        else {
            return AnimDamageStep::resume_at_continue();
        };
        let Some(coord) = anim_absolute_coord(
            &self.substrate.entities,
            &self.substrate.anims,
            self.map.resolved_terrain.as_ref(),
            id,
        ) else {
            return AnimDamageStep::resume_at_continue();
        };
        let warhead_ref = self.interner.intern(name);
        crate::sim::combat::world_receiver::apply_area_damage(
            self,
            rules,
            overlay_registry,
            crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z),
            whole,
            warhead,
            true,
            (
                crate::sim::combat::RAD_NO_ATTACKER,
                source_house,
                warhead_ref,
            ),
            effects,
        );
        AnimDamageStep::resume_at_continue()
    }
}

/// Phobos `WeaponTypeExt::DetonateAt` from the animation-damage hook: Phobos
/// `BulletExt::Detonate` creates a bullet of the weapon's projectile at the
/// animation's coordinates with its `pTarget` set to the owner object, the
/// detonation source/damage/house and the weapon itself installed, marks it
/// instant and explodes it once. This is [`ProjectileDetonationReason::
/// AttachEffectShot`] (no cluster loop); the target is the animation's owner
/// object rather than Ares's looked-up cell.
#[allow(clippy::too_many_arguments)]
fn phobos_anim_weapon_detonation(
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    id: AnimId,
    weapon: &crate::rules::weapon_type::WeaponType,
    damage: i32,
    coord: crate::sim::projectile::ProjectileCoord,
    source_id: u64,
    source_house: Option<InternedId>,
    target: crate::sim::projectile::ProjectileTarget,
    registry: bool,
) {
    let Some(warhead) = weapon.warhead.as_deref() else {
        return;
    };
    let payload = crate::sim::projectile::ProjectilePayload::new(
        damage,
        interner.intern(warhead),
        weapon
            .projectile
            .as_deref()
            .map(|name| interner.intern(name)),
        weapon.bright,
    )
    .with_installed_weapon(Some(interner.intern(&weapon.id)))
    .with_source_house(source_house);
    let detonation = crate::sim::projectile::ProjectileDetonation {
        projectile_id: id,
        source_id,
        target,
        impact: coord,
        payload,
        reason: crate::sim::projectile::ProjectileDetonationReason::AttachEffectShot,
    };
    call_follow_ups.push(crate::sim::world::CallFollowUp::LogicDetonation {
        detonation,
        registry,
    });
}

fn canonical_f64_bits(value: f64) -> u64 {
    if value.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        value.to_bits()
    }
}

/// `static_cast<int>(std::round(value))` as MSVC x86 compiles it: round half
/// away from zero, then `cvttsd2si` (out of range / NaN -> `INT_MIN`).
fn phobos_round_i32(value: f64) -> i32 {
    let rounded = value.round();
    if rounded.is_finite() && rounded >= f64::from(i32::MIN) && rounded < 2_147_483_648.0 {
        rounded as i32
    } else {
        i32::MIN
    }
}

/// `static_cast<int>(value)` as MSVC x86 compiles it: truncate toward zero,
/// out of range / NaN -> `INT_MIN`.
fn phobos_trunc_i32(value: f64) -> i32 {
    if value.is_finite() && value >= f64::from(i32::MIN) && value < 2_147_483_648.0 {
        value.trunc() as i32
    } else {
        i32::MIN
    }
}

/// Ares AnimClass_Update_DamageDelay's `Weapon=` arm (1000B116..
/// 1000B169): BulletTypeExt::CreateBullet of the weapon's Projectile at
/// the anim's cell, no owner, the computed damage, the weapon's Warhead
/// and Bright, given the weapon, Removed, detonated at the anim's
/// GetCoords and Released. That is the bare `DetonateAtCoord`
/// Fire_Death_Weapon makes (`ProjectileDetonationReason::DeathWeapon`),
/// as its last act ([`crate::sim::world::CallFollowUp::LogicDetonation`]),
/// which the caller applies right after the call. `registry`: whether the
/// caller passed the overlay types.
pub(super) fn anim_weapon_detonation(
    entities: &EntityStore,
    anims: &AnimStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    map: &WorldMap,
    id: AnimId,
    weapon: &crate::rules::weapon_type::WeaponType,
    damage: i32,
    location: Option<crate::sim::projectile::ProjectileCoord>,
    source_id: u64,
    source_house: Option<InternedId>,
    force_bright: bool,
    registry: bool,
) {
    let Some(warhead) = weapon.warhead.as_deref() else {
        return;
    };
    let coord = match location {
        Some(coord) => coord,
        None => {
            let Some(coord) =
                anim_absolute_coord(entities, anims, map.resolved_terrain.as_ref(), id)
            else {
                return;
            };
            crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z)
        }
    };
    let impact = coord;
    let (rx, ry) = (coord.x.div_euclid(256), coord.y.div_euclid(256));
    let target = match (u16::try_from(rx), u16::try_from(ry)) {
        (Ok(rx), Ok(ry)) => crate::sim::projectile::ProjectileTarget::looked_up_cell(
            map.resolved_terrain.as_ref(),
            rx,
            ry,
        ),
        _ => crate::sim::projectile::ProjectileTarget::DummyCell,
    };
    let payload = crate::sim::projectile::ProjectilePayload::new(
        damage,
        interner.intern(warhead),
        weapon.projectile.as_deref().map(|id| interner.intern(id)),
        weapon.bright || force_bright,
    )
    .with_kratos_source_house(source_house)
    .with_installed_weapon(Some(interner.intern(&weapon.id)));
    let detonation = crate::sim::projectile::ProjectileDetonation {
        projectile_id: id,
        source_id,
        target,
        impact,
        payload,
        reason: crate::sim::projectile::ProjectileDetonationReason::DeathWeapon,
    };
    call_follow_ups.push(crate::sim::world::CallFollowUp::LogicDetonation {
        detonation,
        registry,
    });
}

impl Simulation {
    /// The end of a `MakeInfantry=` anim's last loop with no `Next=`
    /// (`AnimClass::AI @ 0x00423AC0`, `0x00424932..0x00424B30`), in order:
    /// 1. ClearCellOccupancy (vt+0xF4 = `0x00426300`) at the stored Location
    ///    (`0x00424963`).
    /// 2. A `MakeInfantry=` above `[General] AnimToInfantry=`'s count
    ///    (`Rules+0xCF4`, signed `JG` at `0x00424982`) creates nothing.
    /// 3. With no owner (`+0x180`) or a defeated one (`+0x1F5`), the first
    ///    house in HouseClass::Array order whose side is `Civilian` becomes
    ///    the owner ([`Simulation::civilian_side_house`],
    ///    `0x0042499C..0x004249D8`). Without one the owner stays, and with
    ///    no owner nothing is created (`0x004249E6`).
    /// 4. `AnimToInfantry=`'s entry's CreateObject (vt+0x8C) for the owner,
    ///    then Unlimbo (vt+0xD8) at the Location facing `0x60` (`0x00424A42`).
    /// 5. A refused Unlimbo steps the stage (`+0xAC`) back one and keeps the
    ///    anim (`0x00424B23`): its next completed frame tries again with a
    ///    new object. Natively the refused one stays in limbo for good, one
    ///    leaked object per completed frame; VERA frees it, as NPatch does
    ///    (below), and the retry still happens. With Ares the refused one is
    ///    UnInit and the anim ends (below).
    /// 6. Placed where the anim's cell (GetCoords, `0x005657A0`) carries the
    ///    bridge flag (`+0x140 & 0x100`) and the Location is above the cell's
    ///    GetCoords Z (`0x00486840`), it moves onto the deck: Mark(UP),
    ///    OnBridge (`+0x8C`), Mark(DOWN) (`0x00424AA0..0x00424AE6`).
    /// 7. Hunt (`0xF`, Queue_Mission vt+0x1E8) unless the owner's IsHuman
    ///    (`+0x1EC`, `0x00424AF2`).
    ///
    /// Returns whether the anim ends; it then completes (`+0x179`) and
    /// UnInits (`0x00424B0A..0x00424B15`).
    ///
    /// Native execution: `tools/superweapon_oracle.py` section
    /// `make_infantry`, replayed in `superweapon::genetic_converter_tests`.
    ///
    /// RESIDUAL: a `MakeInfantry=` equal to the count, or below -1, reads
    /// outside the vector (`0x00424A05`); VERA creates nothing. Retail's only
    /// `MakeInfantry=` anim is GENDEATH (0), and `AnimToInfantry=` holds
    /// BRUTE (production reader).
    pub(crate) fn anim_make_infantry(
        &mut self,
        id: AnimId,
        make_infantry: i32,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some((location, owner)) = self
            .anim(id)
            .map(|anim| (anim.world_coord, anim.owner_house))
        else {
            return true;
        };
        Self::apply_make_infantry_raw_occupation(
            &mut self.substrate,
            &self.map.resolved_terrain,
            location,
            AnimOccupationOperation::Clear,
        );
        let kinds = &rules.general.anim_to_infantry;
        if i64::from(make_infantry) > kinds.len() as i64 {
            return true;
        }
        let Some(kind) = usize::try_from(make_infantry)
            .ok()
            .and_then(|index| kinds.get(index))
        else {
            return true;
        };
        let defeated = |sim: &Self, house: InternedId| {
            sim.houses
                .get(&house)
                .is_some_and(|state| state.is_defeated())
        };
        let owner = if owner.is_none_or(|house| defeated(self, house)) {
            match civilian_side_house(&self.interner, &self.houses, rules) {
                Some(civilian) => {
                    self.substrate.set_anim_owner_house(id, civilian);
                    Some(civilian)
                }
                None => owner,
            }
        } else {
            owner
        };
        let Some(owner) = owner else {
            return true;
        };
        let (rx, ry, _, _, _) = location.to_cell_sub_z();
        // Rules6707DC/67BB10 retains an InfantryType pointer; AnimAI4249F9
        // calls that type's creator, independent of other name registries.
        let Some(object) =
            rules.object_in_category(crate::rules::object_type::ObjectCategory::Infantry, kind)
        else {
            return true;
        };
        let Some(infantry) = self.construct_resolved_object_limbo_at_height(
            object,
            owner,
            rx,
            ry,
            0,
            0,
            rules,
            frame_effects,
        ) else {
            log::debug!("MakeInfantry anim {id}: [{kind}] did not construct");
            return true;
        };
        let placed = self.reveal_constructed_object_at_coord_with_overlay_context(
            infantry,
            crate::sim::components::DriveCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
            MAKE_INFANTRY_UNLIMBO_FACING,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            frame_effects,
        );
        if placed.is_none() {
            // Ares 3.0 AnimClass_Update (1005C3E0, hook 0x424B23): the
            // refused infantryman is UnInit and the anim ends (TimeToDie,
            // UnInit) instead of trying again.
            if rules.ares_form() {
                self.uninit_with_context(
                    infantry,
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                );
                return true;
            }
            // VERA fix, as NPATCH (NPExt bug-fix changelog item 4, issue
            // #2934): natively the refused creation stays in limbo while the
            // anim retries with a fresh allocation on every completed frame,
            // so a mutation over an occupied cell leaks one object per frame
            // until the game stalls. Every game frees the failed creation:
            // its stable ID and constructor draw stay spent, and its house's
            // tracked counts (Remove_Tracking) no longer hold it. The world
            // loses only the leaked object, its count and its planning
            // token (docs/en/npatch-fixes-movement-control.md, #2934). The
            // anim still steps back and retries below.
            self.discard_constructed_limbo(infantry, rules, frame_effects);
            if let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.runtime.current_frame = anim.runtime.current_frame.wrapping_sub(1);
            }
            return false;
        }
        let at = anim_absolute_coord(
            &self.substrate.entities,
            &self.substrate.anims,
            self.map.resolved_terrain.as_ref(),
            id,
        )
        .unwrap_or(location);
        let lift = self.map.resolved_terrain.as_ref().is_some_and(|terrain| {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let cell = cells.lookup_world(at.x, at.y);
            let crate::map::cell_index::NativeCellIdentity::Real(_) = cell else {
                return false;
            };
            let (cell_x, cell_y) = cells.coord(cell);
            cells.flags(cell) & 0x100 != 0
                && location.z
                    > crate::sim::projectile::cell_ground_coord(
                        Some(terrain),
                        cell_x as u16,
                        cell_y as u16,
                    )
                    .z
        });
        if lift {
            self.foot_mark_remove(infantry, rules, overlay_registry);
            if let Some(status) = self.substrate.entities.status_mut(infantry) {
                status.on_bridge_mut().store(true);
            }
            self.foot_mark_put(infantry, rules, overlay_registry);
        }
        let human = self
            .houses
            .get(&owner)
            .is_some_and(|house| house.is_human());
        if !human
            && let Some((entity, mission)) = self.substrate.entities.get_mut_with_mission(infantry)
        {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                mission,
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Hunt),
            );
        }
        true
    }

    pub(crate) fn choose_anim_rate(
        session: &ScenarioSession,
        scenario_rng: &mut SimRng,
        config: &AnimTypeRuntimeConfig,
    ) -> u16 {
        let drawn = anim_random_rate(config, scenario_rng);
        Self::anim_rate(session, config, drawn)
    }

    /// The frame delay from `Rate=` or a drawn `RandomRate=` pick, normalized
    /// to the game speed for `Normalized=` types.
    pub(super) fn anim_rate(
        session: &ScenarioSession,
        config: &AnimTypeRuntimeConfig,
        random_rate: Option<u16>,
    ) -> u16 {
        let delay = random_rate.unwrap_or(config.rate_logic_frames);
        if config.normalized {
            session.game_options().normalized_anim_delay(delay)
        } else {
            delay
        }
    }
}

/// Native `AnimClass::Start @ 0x00424CE0` — the anim's sound emitter.
///
/// `AnimClass::Start @ 0x00424CE0`: it Marks, then
/// `if (Anim+0x198 /* silent */ == 0 && AnimType+0x2F8 != -1)` takes the
/// coordinate through vtable `+0x48` and plays it with `VocClass::PlayAt`,
/// then calls `AnimClass::Middle @ 0x00424F00` when `AnimType+0x298 == 0`.
/// `Middle` is `SpawnsParticle=` looped `NumParticles=` times, `Scorch=`,
/// `Crater=`, `ForceBigCraters=`, and plays nothing. Callers: the
/// constructor for a zero delay (`0x00422702`), and `AnimClass::AI` when
/// the delay countdown reaches zero (`0x004243A1`) or a `Next=` type takes
/// over (`0x00424925`).
///
/// Phobos `AnimClass_Start_DetachedReport` hooks `0x00424CF1` for 6 bytes,
/// replacing `mov al, [esi+0x198]` (resuming at `0x00424CF7`). When the
/// type's `DetachedReport=` is a valid Voc index it calls
/// `VocClass::PlayAt @ 0x007509E0` with the anim's `GetCoords()` and a null
/// handle before the silent check, so the cue is independent of the
/// `StartSound=` handle and still plays under `NoEffects`.
///
/// `AnimType+0x2F8` is one slot: `AnimTypeClass::ReadINI @ 0x00427D00`
/// reads `Report=` into it only when `StartSound=` resolved to `-1`
/// (`0x00428344..0x004283BC`); `config.start_sound` holds that slot.
///
/// Constructor-time starts read the match's overlay types too, so a
/// one-frame marking anim (no retail anim has one) marks at construction.
pub(super) fn anim_start(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &crate::sim::scenario_session::ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    id: AnimId,
    config: &AnimTypeRuntimeConfig,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    houses: Option<&crate::sim::houses::Houses>,
) {
    // Phobos `AnimClass_Start_DetachedReport` @ 0x00424CF1: the hook runs
    // before the silent check at 0x00424CF7, so this cue plays even when
    // `NoEffects` is set and never owns the anim's StartSound handle.
    if rules.phobos()
        && let Some(detached_report) = config.phobos_detached_report.as_deref()
        && let Some(world) = anim_absolute_coord(
            &substrate.entities,
            &substrate.anims,
            resolved_terrain.as_ref(),
            id,
        )
    {
        sounds.emit(SimSoundEvent::voc_at_world_coord(
            rules.sound_name(detached_report),
            world,
        ));
    }
    let sound_name = substrate.anims.get(id).and_then(|anim| {
        (!anim.no_effects())
            .then(|| config.start_sound.as_deref())
            .flatten()
            .map(|name| rules.sound_name(name))
    });
    if let Some(sound_name) = sound_name
        && let Some(world) = anim_absolute_coord(
            &substrate.entities,
            &substrate.anims,
            resolved_terrain.as_ref(),
            id,
        )
    {
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.start_sound_active = true;
        }
        sounds.emit(SimSoundEvent::AnimationStarted {
            anim_id: id,
            sound_id: sound_name,
            world,
        });
    } else if substrate
        .anims
        .get(id)
        .is_some_and(|anim| anim.start_sound_active)
    {
        // Start424D32 clears the prior start handle when NoEffects is
        // set or the new type has no StartSound. A late TAction41 flag
        // never cancels the constructor's sound before this later Start.
        if let Some(world) = anim_absolute_coord(
            &substrate.entities,
            &substrate.anims,
            resolved_terrain.as_ref(),
            id,
        ) {
            sounds.emit(SimSoundEvent::AnimationStopped {
                anim_id: id,
                stop_sound_id: None,
                world,
            });
        }
        substrate
            .anims
            .get_mut(id)
            .expect("restarting animation remains present")
            .start_sound_active = false;
    }
    if middle_frame(config).is_none() {
        anim_middle(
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
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            binary_frame,
            id,
            config,
            rules,
            overlay_registry,
            houses,
        );
    }

    // AnimClass::Start424D5F..424EF3, original gamemd instructions:
    // the constructor reaches this before TAction41's late NoEffects.
    // Middle may run callbacks, so read the live instance/type again.
    let Some(type_id) = substrate
        .anims
        .get(id)
        .filter(|anim| !anim.no_effects())
        .map(|anim| anim.type_id())
    else {
        return;
    };
    if !interner
        .anim_type_config(type_id, rules)
        .is_some_and(|config| config.tiberium_chain_reaction)
    {
        return;
    }
    let (Some(coord), Some(location)) = (
        anim_absolute_coord(
            &substrate.entities,
            &substrate.anims,
            resolved_terrain.as_ref(),
            id,
        ),
        substrate.anims.get(id).map(|anim| anim.world_coord),
    ) else {
        return;
    };
    // The tail's reads of the anim are these two: the world runs it after
    // the turn ([`AnimFollowUp::ChainReaction`]).
    substrate
        .anims
        .push_follow_up(AnimFollowUp::ChainReaction { coord, location });
}

/// What [`begin_chain_reaction`] leaves its world caller once
/// the mineral was reduced: the strike at the stored Location, then
/// [`finish_chain_reaction`] for the reduced cell.
#[derive(Clone, Copy)]
pub(super) struct ChainReaction<'r> {
    /// The reduced cell.
    pub(super) cell: (u16, u16),
    /// The strike's centre, the raw stored Location.
    pub(super) coord: crate::sim::projectile::ProjectileCoord,
    pub(super) damage: i32,
    /// The strike's warhead and its id, when the name resolves; without
    /// one there is no strike.
    pub(super) warhead: Option<(&'r crate::rules::warhead_type::WarheadType, InternedId)>,
}

/// `AnimClass::Start @ 0x00424D5F..0x00424EF3`'s mineral tail, which
/// Start leaves for the world ([`AnimFollowUp::ChainReaction`]), up to
/// its strike: the mineral in the cell under `coord` (GetCoords as Start
/// read it) is reduced and may throw a Debris anim. A mod's invalid
/// Tiberium Image stops it.
///
/// Answers the strike at `location` (the stored Location) once the
/// mineral was reduced. The world caller
/// ([`Simulation::apply_anim_follow_up`]) makes it (`apply_area_damage`,
/// affects-tiberium false, when the warhead resolves), then
/// [`finish_chain_reaction`].
pub(super) fn begin_chain_reaction<'r>(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    coord: AnimWorldCoord,
    location: AnimWorldCoord,
    rules: &'r RuleSet,
    houses: Option<&crate::sim::houses::Houses>,
) -> Result<Option<ChainReaction<'r>>, AnimSpawnError> {
    let ares = rules.ares_form();
    let registry = rules.overlay_registry();
    let cell = {
        let Some(terrain) = map.resolved_terrain.as_ref() else {
            return Ok(None);
        };
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        match crate::sim::movement::ground_pose::query_object_cell(
            &cells,
            crate::sim::components::DriveCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            },
        ) {
            receiver @ crate::map::cell_index::NativeCellIdentity::Real(_) => {
                let (x, y) = cells.coord(receiver);
                (x as u16, y as u16)
            }
            crate::map::cell_index::NativeCellIdentity::Dummy => {
                if cells.dummy().overlay_fields().0.is_some_and(|overlay| {
                    registry.flags(overlay).is_some_and(|flags| flags.tiberium)
                }) {
                    log::warn!("Anim.Start mineral-bearing shared Dummy mutation is unsupported");
                }
                return Ok(None);
            }
        }
    };
    let resource = map
        .overlay_grid
        .as_ref()
        .filter(|grid| cell.0 < grid.width() && cell.1 < grid.height())
        .map(|grid| {
            crate::sim::tiberium::tiberium_cell_view(grid, registry, &rules.tiberium_types, cell)
        })
        .transpose()?
        .flatten();
    let Some(resource) = resource else {
        return Ok(None);
    };
    // Retain the selected class across removal; the cleared overlay no
    // longer identifies its Debris or Color (424DAA..424DC0).
    let mineral = rules
        .tiberium_types
        .get(resource.tiberium_type)
        .expect("resolved mineral type");
    Simulation::reduce_tiberium_at_with_native_context(
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        substrate,
        &mut map.resolved_terrain,
        &mut map.overlay_grid,
        dirty_cells,
        cell,
        i32::from(resource.overlay_data) + 1,
        rules,
        Some(registry),
    )?;
    // Reduce480A80 publishes Recalc's caches before the child constructor.
    // No zone repair belongs to that first Recalc.
    crate::sim::world::publish_recalculated_cells(
        playfield_bounds,
        &substrate.entities,
        interner,
        &mut map.zone_grid,
        &mut map.path_grid,
        &mut map.structure_navigation_cells,
        map.resolved_terrain.as_ref(),
        map.bridge_state.as_ref(),
        map.overlay_grid.as_ref(),
        rules,
        &[cell],
    );
    let debris = mineral.debris();
    let throw_debris = if ares {
        // Ares 3.0 10050D50 (hook 0x424DD3), after the Debris count test:
        // RandomRanged(0, 99) < Debris.Chance replaces the one-in-three draw.
        !debris.is_empty() && rng.next_range_i32_inclusive(0, 99) < mineral.ares().debris_chance()
    } else {
        // 424DDF..424DF3 uses one signed raw draw. Only zero is consumed:
        // abs(raw % 3)==0 also matches wrapped abs(raw)%3==0 at INT_MIN.
        !debris.is_empty() && rng.next_raw_abs_modulo(3) == 0
    };
    if throw_debris {
        let mut child_coord = coord;
        child_coord.z = child_coord.z.wrapping_add(10);
        let selected = rng.next_range_u32_inclusive(0, (debris.len() - 1) as u32) as usize;
        let (rx, ry, sub_x, sub_y, level) = child_coord.to_cell_sub_z();
        let type_name = interner.intern(&debris[selected]);
        let descriptor = AnimClassSpawnDescriptor {
            draw_flags: 0x600,
            ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, level)
        };
        match spawn_anim_at_world_with_constructor(
            object_placement_scope.depth(),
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
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            dirty_cells,
            alpha_shapes,
            rules,
            descriptor,
            child_coord,
            AnimConstructorInput::Runtime,
            houses,
        ) {
            Ok(child) => {
                // 424E72..424E95 assigns Convert and retained Cell
                // light AFTER all child constructor/Start callbacks.
                if let Ok(entry) = u8::try_from(mineral.color_scheme() / 2) {
                    substrate.anims.set_anim_remap(
                        child,
                        AnimRemap::ColorScheme(crate::rules::house_colors::HouseColorIndex(entry)),
                    );
                }
                retain_anim_cell_light(lighting_sources, child, Some(cell));
            }
            Err(error) => {
                log::warn!("Anim.Start mineral Debris failed to construct: {error}")
            }
        }
    }
    // The damage centre is raw Object.Location, whereas the retained Cell
    // and child above use GetCoords. Zero damage still leaves the suffix.
    // Ares 3.0 10050DA0 (hook 0x424EC5): the mineral's ExplosionWarhead
    // and ExplosionDamage, else C4Warhead and TiberiumExplosionDamage.
    let (warhead_name, damage) = if ares {
        (
            mineral
                .ares()
                .explosion_warhead(Some(rules.bridge_warheads.c4_name.as_str())),
            mineral
                .ares()
                .explosion_damage(rules.combat_damage.tiberium_explosion_damage),
        )
    } else {
        (
            Some(rules.bridge_warheads.c4_name.as_str()),
            rules.combat_damage.tiberium_explosion_damage,
        )
    };
    let raw = location;
    let warhead = if let Some(warhead_name) = warhead_name
        && let Some(warhead) = rules.warhead(warhead_name)
    {
        Some((warhead, interner.intern(warhead_name)))
    } else {
        None
    };
    Ok(Some(ChainReaction {
        cell,
        coord: crate::sim::projectile::ProjectileCoord::new(raw.x, raw.y, raw.z),
        damage,
        warhead,
    }))
}

/// The mineral tail's end after its strike (Start424EDA/424EE8/424EF3):
/// a distinct, unconditional second Recalc -> AssignOrphaned ->
/// hierarchy update of the reduced `cell`, never a second Reduce.
pub(super) fn finish_chain_reaction(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    map: &mut WorldMap,
    cell: (u16, u16),
    rules: &RuleSet,
) {
    if let (Some(grid), Some(terrain)) = (map.overlay_grid.as_mut(), map.resolved_terrain.as_mut())
    {
        grid.recalculate_runtime_cell(terrain, rules.overlay_registry(), cell);
    }
    crate::sim::world::publish_cell_and_assign_orphaned_zone(
        playfield_bounds,
        entities,
        interner,
        &mut map.zone_grid,
        &mut map.path_grid,
        &mut map.structure_navigation_cells,
        map.resolved_terrain.as_ref(),
        map.bridge_state.as_ref(),
        map.overlay_grid.as_ref(),
        rules,
        cell,
        None,
    );
}

/// `AnimClass::Middle @ 0x00424F00`: marks the ground under the anim.
///
/// The size is the type's middle-frame size (`ArtEntry::frame_width`,
/// 30 x 30 without an image). Nothing lands when the anim stands 30
/// leptons or more above the ground (`vtable+0x1C8`, `ObjectClass::
/// GetHeight @ 0x005F5F40`, measured from the stored Location; anims
/// never set OnBridge). The marks land at `GetCoords` (`vtable+0x48`).
///
/// Before the mark-height gate,425008..42504B sends SpawnsParticle to
/// the shared GasCloudSys NumParticles times at the raw Location.
fn anim_middle(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &crate::sim::scenario_session::ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    id: AnimId,
    config: &AnimTypeRuntimeConfig,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    houses: Option<&crate::sim::houses::Houses>,
) {
    if let Some(kind) = config
        .spawns_particle
        .as_deref()
        .and_then(|name| rules.p_type_id_by_name(name))
        && let Some(coord) = substrate.anims.get(id).map(|anim| anim.world_coord)
    {
        let spread = rules.ares_form() && config.ares_spawns_particle_range != [0, 0];
        if spread {
            ares_spawn_particles_around(
                substrate,
                interner,
                terrain_objects,
                rng,
                native_unique_ids_slot,
                lifecycle_test_events,
                projectiles,
                resolved_terrain.as_ref(),
                shared_cell_dummy,
                alpha_shapes,
                id,
                kind,
                config,
                rules,
            );
        } else {
            for _ in 0..config.num_particles {
                spawn_gas_particle(
                    substrate,
                    interner,
                    terrain_objects,
                    rng,
                    native_unique_ids_slot,
                    lifecycle_test_events,
                    projectiles,
                    resolved_terrain.as_ref(),
                    alpha_shapes,
                    kind,
                    glam::IVec3::new(coord.x, coord.y, coord.z),
                    rules,
                );
            }
        }
    }
    let phobos_fire = rules.phobos() && (config.scorch || config.flamer);
    if !(config.scorch || config.crater) && !phobos_fire {
        return;
    }
    let (Some(stored), Some(coord)) = (
        substrate.anims.get(id).map(|anim| anim.world_coord),
        anim_absolute_coord(
            &substrate.entities,
            &substrate.anims,
            resolved_terrain.as_ref(),
            id,
        ),
    ) else {
        return;
    };
    let stored = crate::sim::projectile::ProjectileCoord::new(stored.x, stored.y, stored.z);
    let ground = crate::sim::projectile::projectile_ground_z(
        resolved_terrain.as_ref(),
        &effective_shared_cell_dummy(resolved_terrain.as_ref(), shared_cell_dummy),
        stored,
    );
    if stored.z.wrapping_sub(ground) >= ANIM_MIDDLE_MAX_HEIGHT {
        return;
    }
    if phobos_fire {
        let parent = substrate.anims.get(id).map(|anim| {
            let land_type = resolved_terrain
                .as_ref()
                .map(|terrain| {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                    let cell = cells.lookup_world(coord.x, coord.y);
                    let land_type = cells.land_type(cell);
                    u8::try_from(land_type).unwrap_or(u8::MAX)
                })
                .unwrap_or(0);
            crate::sim::anim_class::phobos_fire::FireAnimParent {
                coord: AnimWorldCoord {
                    x: coord.x,
                    y: coord.y,
                    z: coord.z,
                },
                land_type,
                owner_house: anim.owner_house,
                owner_object: anim.owner_entity,
                invoker: anim.invoker,
                invoker_house: anim.invoker_house,
            }
        });
        if let Some(parent) = parent {
            let mut world = crate::sim::anim_class::phobos_fire::FireAnimWorld {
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
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                houses,
                rules,
            };
            crate::sim::anim_class::phobos_fire::spawn_phobos_fire_anims(
                &mut world, parent, config,
            );
        }
    }
    if !(config.scorch || config.crater) {
        return;
    }
    // The middle frame's size is on the ART entry, which the lookup
    // finds by the name in ASCII uppercase, on the stack.
    let (width, height) = substrate
        .anims
        .get(id)
        .and_then(|anim| rules.art().get(interner.resolve(anim.type_id)))
        .map_or((30, 30), |entry| {
            (i32::from(entry.frame_width), i32::from(entry.frame_height))
        });
    let marks = crate::sim::combat::smudge_dispatch::AnimMiddleMarks {
        scorch: config.scorch,
        crater: config.crater,
        force_big_craters: config.force_big_craters,
        width,
        height,
        // Phobos `AnimClass_Middle_CraterDestroyTiberium` @ 0x004250E1:
        // `Crater.DestroyTiberium=` overrides the `[General]` default; with
        // Phobos off the stock `Reduce_Tiberium` call always runs.
        destroy_tiberium: !rules.phobos()
            || config
                .phobos_crater_destroy_tiberium
                .unwrap_or(rules.general.anim_crater_destroy_tiberium),
    };
    let coord = crate::sim::smudge_grid::SimCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    };
    // The smudge object the marks construct is retired after the turn
    // ([`AnimFollowUp::RetireSmudge`]).
    if let Some(smudge) = place_smudge_request(
        object_placement_scope_depth,
        &mut substrate.next_stable_object_id,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        &*terrain_objects,
        ore_growth_config,
        ore_growth_state,
        rng,
        native_unique_ids_slot,
        resolved_terrain,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        binary_frame,
        rules,
        overlay_registry,
        crate::sim::combat::SmudgeSpawnRequest::AnimMiddle { coord, marks },
    ) {
        substrate
            .anims
            .push_follow_up(AnimFollowUp::RetireSmudge(smudge));
    }
}

/// Ares 3.0 AnimClass_Expired_SpawnsParticle (1000AE40, hook 0x425002,
/// resuming at 0x42504D): each of the NumParticles particles lands at
/// `|RandomRanged(min, max)|` leptons from the anim's GetCoords, at an
/// angle drawn within its share of the circle (`RandomRanged(1,
/// 0x7FFFFFFF)` times 1/0x7FFFFFFF), keeping the anim's height above the
/// floor (`0x00578080`). The arithmetic is the DLL's x87 code; its CRT
/// cos/sin are libm's.
fn ares_spawn_particles_around(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
    kind: crate::rules::particle_type::ParticleTypeId,
    config: &AnimTypeRuntimeConfig,
    rules: &RuleSet,
) {
    use crate::util::native_x87::NativeF64Bits as Bits;
    let Some(coord) = anim_absolute_coord(&substrate.entities, &substrate.anims, terrain, id)
    else {
        return;
    };
    let floor = |terrain: Option<&ResolvedTerrainGrid>,
                 shared_cell_dummy: &SharedCellDummy,
                 x: i32,
                 y: i32,
                 z: i32| {
        crate::sim::projectile::projectile_ground_z(
            terrain,
            &effective_shared_cell_dummy(terrain, shared_cell_dummy),
            crate::sim::projectile::ProjectileCoord::new(x, y, z),
        )
    };
    let height = coord
        .z
        .wrapping_sub(floor(terrain, shared_cell_dummy, coord.x, coord.y, coord.z));
    let load = |value: f64| {
        X87Chop53::load_f64(Bits::from_bits(value.to_bits())).expect("finite constant")
    };
    let store = |value| f64::from_bits(X87Chop53::store_f64(value).map_or(0, Bits::bits));
    let count = config.num_particles;
    let step =
        X87Chop53::div(load(6.283185307179586), X87Chop53::load_i32(count)).map_or(0.0, store);
    let [minimum, maximum] = config.ares_spawns_particle_range;
    let mut angle = 0.0;
    for _ in 0..count {
        let distance = rng
            .next_range_i32_inclusive(minimum, maximum)
            .wrapping_abs();
        let value = rng.next_range_i32_inclusive(1, 0x7FFF_FFFF);
        let radians = store(X87Chop53::add(
            X87Chop53::mul(
                X87Chop53::mul(X87Chop53::load_i32(value), load(4.656612873077393e-10)),
                load(step),
            ),
            load(angle),
        ));
        let (cos, sin) = (libm::cos(radians), libm::sin(radians));
        let along = |trig: f64| {
            ares_truncate_x87(X87Chop53::mul(X87Chop53::load_i32(distance), load(trig)))
        };
        let x = along(cos).wrapping_add(coord.x);
        let y = coord.y.wrapping_sub(along(sin));
        let z = floor(terrain, shared_cell_dummy, x, y, coord.z).wrapping_add(height);
        spawn_gas_particle(
            substrate,
            interner,
            terrain_objects,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            terrain,
            alpha_shapes,
            kind,
            glam::IVec3::new(x, y, z),
            rules,
        );
        angle = store(X87Chop53::add(load(angle), load(step)));
    }
}

pub(super) fn switch_anim_type(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
    next: &str,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    houses: Option<&crate::sim::houses::Houses>,
) {
    // `Next=` is held as a name and interned only once its config is
    // found: a switch can be the name's first use, and interned ids are
    // saved and hashed in the order of their first use.
    let Some(config) = rules.art().anim_runtime_config(next) else {
        destroy_anim(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
        );
        return;
    };
    let Some((effective_end, effective_loop_end)) = effective_bounds(config) else {
        destroy_anim(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
        );
        return;
    };
    let type_id = interner.intern(next);
    let rate_reload = Simulation::choose_anim_rate(session, &mut *rng, config);
    let frame_timer = CdTimer::started(session.binary_frame() as i32, i32::from(rate_reload));
    let stop_sound_id = config
        .stop_sound
        .as_deref()
        .map(|sound| interner.intern(sound));
    // A remapped anim's new type is a new atlas key.
    substrate.anims.note_look(id);
    if let Some(anim) = substrate.anims.get_mut(id) {
        anim.type_id = type_id;
        anim.phobos_attached_position = if rules.phobos() {
            config.phobos_attached_anim_position
        } else {
            crate::rules::art_data::AttachedAnimPosition::Default
        };
        anim.damage_accumulator = NativeF64Bits::POSITIVE_ZERO;
        anim.effective_end = effective_end;
        anim.effective_loop_end = effective_loop_end;
        anim.stop_sound_id = stop_sound_id;
        // 0x00424913..0x0042491F: Value (+0xAC) takes Next's Start as
        // written, though it is otherwise relative to Start, so the first
        // drawn frame is twice Start; the step (+0xC4) keeps the old
        // type's direction. Retail Next targets all have Start=0 and no
        // Reverse=, where this equals a fresh start.
        anim.runtime.current_frame = config.start;
        anim.runtime.delay_remaining = 0;
        anim.runtime.rate_reload = rate_reload;
        anim.runtime.frame_timer = frame_timer;
        anim.runtime.loop_remaining = native_loop_remaining(config.loop_count, 1);
        anim.runtime.first_ai_guard = false;
        anim.runtime.inactive = false;
    }
    // Phobos `AnimClass_AI_Next` (`0x00424807`, `Ext/Anim/Hooks.cpp:246..266`):
    // a Next type with a different `AttachedSystem=` deletes the old system
    // and creates the new one; an unchanged system stays.
    if rules.phobos() {
        let desired = config
            .phobos_attached_system
            .as_deref()
            .and_then(|name| rules.ps_type_id_by_name(name));
        let (old_system, world_coord) =
            substrate
                .anims
                .get(id)
                .map_or((None, AnimWorldCoord { x: 0, y: 0, z: 0 }), |anim| {
                    (
                        anim.attached_system,
                        crate::sim::anim_class::anim_absolute_coord(
                            &substrate.entities,
                            &substrate.anims,
                            resolved_terrain.as_ref(),
                            id,
                        )
                        .unwrap_or(AnimWorldCoord { x: 0, y: 0, z: 0 }),
                    )
                });
        let old_type = old_system.and_then(|system_id| {
            substrate
                .particle_systems
                .get(system_id)
                .map(|system| system.type_id())
        });
        if old_system.is_some() && old_type != desired {
            if let Some(system_id) = old_system {
                if let Some(system) = substrate.particle_systems.get_mut(system_id) {
                    system.detach_anim_owner();
                }
                substrate
                    .call_follow_ups
                    .push(crate::sim::world::CallFollowUp::Teardown(
                        crate::sim::world::Teardown::DeleteParticleSystem { id: system_id },
                    ));
            }
            if let Some(anim) = substrate.anims.get_mut(id) {
                anim.attached_system = None;
            }
        }
        if desired.is_some()
            && substrate
                .anims
                .get(id)
                .is_some_and(|anim| anim.attached_system.is_none())
            && let Some(system_type) = desired
        {
            crate::sim::anim_class::spawn::phobos_create_attached_system(
                substrate,
                &*interner,
                terrain_objects,
                native_unique_ids_slot,
                lifecycle_test_events,
                projectiles,
                resolved_terrain,
                alpha_shapes,
                system_type,
                id,
                world_coord,
                rules,
            );
        }
    }
    anim_start(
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
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        session.binary_frame(),
        id,
        config,
        rules,
        overlay_registry,
        houses,
    );
    // `Next=` replaces the anim's Type, so its Layer and UseObjectLayer answer
    // may change. Unattached anims update only when the resolved layer differs;
    // an attached anim's layer is refreshed only by the Phobos Jumpjet/Fly
    // HasParachute DisplayClass::Submit wrapper, never by Next= itself.
    refresh_anim_display_after_type_switch(
        substrate,
        &*interner,
        resolved_terrain.as_ref(),
        id,
        rules,
    );
}

fn refresh_anim_display_after_type_switch(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
    rules: &RuleSet,
) {
    let Some(anim) = substrate.anims.get(id) else {
        return;
    };
    if anim.owner_entity.is_some() || anim.owner_terrain.is_some() {
        return;
    }
    super::submit_anim_display(substrate, interner, terrain, id, rules);
}

/// The damage step's gate (`AnimClass::AI 0x00424513..0x00424532`): the
/// type's Damage is above zero (zero, negative and unordered are refused) and
/// the anim does not bounce (`+0x194`).
pub(super) fn deals_frame_damage(config: &AnimTypeRuntimeConfig, anim: &AnimObject) -> bool {
    f64::from_bits(config.damage.bits()) > 0.0 && anim.bounce.is_none()
}

/// `0x0042465D..0x00424687`: the committed stage reaching the type's middle
/// frame (`+0x298`, zero meaning Start already ran Middle) calls Middle
/// unless the anim is bouncing (`+0x194`, the constructor's byte, which a
/// `Next=` switch keeps), before the boundary tail.
pub(super) fn reaches_middle(config: &AnimTypeRuntimeConfig, anim: &AnimObject) -> bool {
    anim.bounce.is_none() && is_middle_frame(config, anim.runtime.current_frame)
}

pub(super) fn is_middle_frame(config: &AnimTypeRuntimeConfig, frame: i32) -> bool {
    middle_frame(config).is_some_and(|middle| config.start.wrapping_add(frame) == middle)
}

/// `AnimClass::Middle @ 0x00424F00`'s height gate (`0x00425057`).
pub(crate) const ANIM_MIDDLE_MAX_HEIGHT: i32 = 30;

/// The type's bound middle frame (`AnimTypeClass+0x298` in YR). Start runs
/// Middle immediately when that frame is zero.
pub(super) fn middle_frame(config: &AnimTypeRuntimeConfig) -> Option<i32> {
    // Only a reached YR ART reader can derive Middle from a bare count.
    // An unread type uses the value its edition's constructor bound.
    config
        .middle_frame
        .or_else(|| {
            config
                .raw_shp_frame_count
                .filter(|_| config.art_body_read)
                .map(|raw| raw / 2)
        })
        .filter(|&middle| middle != 0)
}

pub(super) fn native_loop_remaining(loop_count: i32, constructor_loop: i32) -> u8 {
    // gamemd-derived: `AnimClass::Constructor @ 0x00421EA0`, branch at
    // 0x004226BF. The constructor argument is compared as signed before its
    // low byte participates in the wrapping LoopCount multiplication.
    let constructor_factor = if constructor_loop > 1 {
        constructor_loop as u8
    } else {
        1
    };
    (loop_count as u8).wrapping_mul(constructor_factor).max(1)
}

/// Ares.dll's float-to-int conversion (100772B0): toward zero, and the
/// integer indefinite (`i32::MIN`) for NaN or a value out of range.
pub(super) fn ares_truncate(value: f64) -> i32 {
    X87Chop53::load_f64(NativeF64Bits::from_bits(value.to_bits()))
        .map_or(i32::MIN, ares_truncate_x87)
}

fn ares_truncate_x87(value: crate::util::native_x87::X87Value) -> i32 {
    X87Chop53::ftol_i64(value)
        .ok()
        .and_then(|value| i32::try_from(value).ok())
        .unwrap_or(i32::MIN)
}

/// `0x004242CA..0x004242DF`: a separation of 1, else the signed frame count
/// modulo the separation (IDIV), so a negative separation also spawns.
/// Ares hooks 0x004242CA (`AnimClass_Update_FixIE_TrailerSeperation`,
/// Ares.dll `1000B210`): a separation below 1 jumps to 0x00424322 and spawns
/// none; 1 and above take the IDIV.
/// RESIDUAL: gamemd faults dividing by a zero `TrailerSeperation=`; VERA
/// spawns no trailer there.
pub(super) fn trailer_cadence_matches(binary_frame: u64, separation: i32, ares: bool) -> bool {
    if ares && separation < 1 {
        return false;
    }
    separation == 1 || (separation != 0 && (binary_frame as i32).wrapping_rem(separation) == 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AnimBoundary {
    Continue,
    Bounce,
    Loop,
    Complete,
}

/// Native AnimClass::AI committed-frame tail, 0x0042468C..0x004247B1.
/// Native boundary/reset goldens: tools/anim_oracle/boundary.json. The direction
/// flags select the reverse endpoint and reset; the signed frame step does not.
pub(super) fn advance_anim_boundary(
    anim: &mut AnimObject,
    config: &AnimTypeRuntimeConfig,
) -> AnimBoundary {
    advance_runtime_boundary(
        &mut anim.runtime,
        anim.effective_end,
        anim.effective_loop_end,
        config,
    )
}

/// A frame boundary advances only the clock. Owner links, visuals and
/// ordered callbacks remain with the animation store and the caller.
pub(super) fn advance_runtime_boundary(
    runtime: &mut super::AnimRuntime,
    effective_end: i32,
    effective_loop_end: i32,
    config: &AnimTypeRuntimeConfig,
) -> AnimBoundary {
    let stage = runtime.current_frame;
    let last_loop = runtime.loop_remaining <= 1;
    let loop_end = effective_loop_end.wrapping_sub(config.start);

    // 0x0042468C..0x004246DC: ping-pong has its own lower-end equality test,
    // returns immediately after NEG, and does not consume a loop.
    if config.ping_pong
        && if last_loop {
            stage >= effective_end || stage == 0
        } else {
            stage >= loop_end || stage == config.start
        }
    {
        runtime.frame_step = runtime.frame_step.wrapping_neg();
        return AnimBoundary::Bounce;
    }

    let reverse = config.reverse || runtime.constructor_reverse;
    let upper_end = if last_loop { effective_end } else { loop_end };
    // 0x0042470C..0x00424738: Shadow adds the forward LoopEnd-Start boundary
    // even on the final loop. It does not replace the ordinary End test.
    if !(stage >= upper_end
        || (config.shadow && !reverse && stage >= loop_end)
        || (reverse && stage <= 0))
    {
        return AnimBoundary::Continue;
    }
    if runtime.loop_remaining != 0 && runtime.loop_remaining != u8::MAX {
        runtime.loop_remaining -= 1;
    }
    if runtime.loop_remaining == 0 {
        return AnimBoundary::Complete;
    }
    // 0x0042477B..0x004247AB: reset from the two reverse flags, independently of
    // the current (possibly ping-pong-negated) frame step.
    runtime.current_frame = if reverse {
        effective_loop_end
    } else {
        config.loop_start.wrapping_sub(config.start)
    };
    AnimBoundary::Loop
}
