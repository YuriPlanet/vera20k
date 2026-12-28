//! Building animation lifecycle, sidebar UI tick, and sound playback.
//!
//! The shared sound consumer runs at reached simulation boundaries and the
//! frame tail. Periodic animation/audio/UI updates follow simulation advancement.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::PlatformState;
use crate::app::input::commands::preferred_local_owner_name;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::{PresentationMatch, PresentationMatchMut};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::sim::production;
use crate::ui::game_screen::GameScreen;

/// The tactical listener shared by inline and frame-tail sound consumption.
pub fn sound_listener(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
) -> crate::audio::sfx::SpatialListener {
    let (tactical_width, tactical_height) = crate::app::input::camera::tactical_viewport_size(
        platform,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    // The listener sits at the battlefield's corner, which a layout may set
    // in from the frame's corner, where the camera is.
    let origin = crate::app::input::camera::tactical_origin_world(
        platform,
        renderer,
        screen,
        &match_state.input,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    crate::audio::sfx::SpatialListener {
        tactical_width: tactical_width as i32,
        tactical_height: tactical_height as i32,
        origin_x: match_state.input.camera_x() + origin.0,
        origin_y: match_state.input.camera_y() + origin.1,
        zoom: match_state.input.zoom_level(),
        distance_sound: settings.plays_distance_sound(platform.capture.choices()),
    }
}

/// Refresh retained750E20 sources using the same spatial decision owner
/// as inline delivery, before the common audio pump (including paused frames).
pub fn refresh_coordinate_sound_gains(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &RetailOptionsProfile,
) {
    let listener = sound_listener(platform, renderer, screen, match_state, settings);
    if let Some(sfx) = sfx_player.as_mut() {
        sfx.set_camera_height(listener.camera_height());
    }
    let sim = match_state
        .sim_runtime
        .presentation()
        .map(|runtime| runtime.simulation.client_world());
    let local_owner = preferred_local_owner_name(&match_state.sim_runtime);
    let Some(catalog) = process_assets.audio_catalog() else {
        return;
    };
    let spatial =
        SoundSpatialContext::new(catalog.sounds(), &listener, sim, local_owner.as_deref());
    if let Some(sfx) = sfx_player.as_mut() {
        sfx.refresh_coordinate_sound_gains(|key, source, seen_blast| {
            spatial.blast_gain_for(key, Some(source), seen_blast)
        });
    }
}

/// The cell test `VocClass::CalcVolumeAndPan` makes for a `Type=SHROUD`
/// sound (`0x00750B51..0x00750B9B`): the null cell `(0,0)` (the static
/// `[0x00B1D310]` pair) is always silent, and any other cell is silent while
/// both of the local player's ground bits `CellClass+0x12C & 0x18` are clear.
fn shroud_cell_silences(
    fog: &crate::sim::vision::FogState,
    owner: crate::sim::intern::InternedId,
    rx: u16,
    ry: u16,
) -> bool {
    (rx, ry) == (0, 0) || !fog.has_ground_bits(owner, rx, ry)
}

/// Borrowed process sources and listener for one synchronous sound delivery.
/// The simulation is supplied only for the duration of `consume`.
pub struct SoundPlaybackInputs<'a> {
    pub assets: &'a crate::assets::asset_manager::AssetManager,
    pub catalog: &'a crate::app::process_assets::ProcessAudioCatalog,
    pub listener: crate::audio::sfx::SpatialListener,
}

struct SoundSpatialContext<'a> {
    registry: &'a crate::rules::sound_ini::SoundRegistry,
    listener: &'a crate::audio::sfx::SpatialListener,
    sim: Option<crate::sim::world::ClientWorld<'a>>,
    local_owner_id: Option<crate::sim::intern::InternedId>,
}

impl<'a> SoundSpatialContext<'a> {
    fn new(
        registry: &'a crate::rules::sound_ini::SoundRegistry,
        listener: &'a crate::audio::sfx::SpatialListener,
        sim: Option<crate::sim::world::ClientWorld<'a>>,
        local_owner: Option<&str>,
    ) -> Self {
        Self {
            registry,
            listener,
            sim,
            local_owner_id: local_owner
                .and_then(|name| sim.and_then(|sim| sim.interner().get(name))),
        }
    }

    /// The match and the player whose sight limits what is heard; `None` for
    /// an observer, who sees it all.
    fn limited_view(
        &self,
    ) -> Option<(
        crate::sim::world::ClientWorld<'a>,
        crate::sim::intern::InternedId,
    )> {
        let (sim, owner) = (self.sim?, self.local_owner_id?);
        (!sim.session().watcher_observes()
            && !sim.session().replay_observer()
            && !sim.session().is_observer_house(owner))
        .then_some((sim, owner))
    }

    fn shrouded(&self, rx: u16, ry: u16) -> bool {
        self.limited_view()
            .is_some_and(|(sim, owner)| shroud_cell_silences(sim.fog(), owner, rx, ry))
    }

    /// Whether the player is shown what happens at this cell right now.
    fn in_sight(&self, rx: u16, ry: u16) -> bool {
        self.limited_view().is_none_or(|(sim, owner)| {
            sim.fog().shows_objects_to(
                owner,
                rx,
                ry,
                sim.requires_local_sight(owner),
                sim.resolved_terrain(),
            )
        })
    }

    /// `None` is native volume below 0.05: no event playback. A retained
    /// Voc750E20 request still keeps its coordinate for the service phase.
    fn gain_for(
        &self,
        sound_id: &str,
        source: Option<crate::audio::events::SoundSource>,
    ) -> Option<crate::audio::sfx::SpatialGain> {
        use crate::audio::sfx::{SpatialGain, SpatialSource, spatial_gain};

        let Some(source) = source else {
            return Some(SpatialGain::CENTRED_FULL);
        };
        let facts = self.registry.get(sound_id).map_or_else(
            || SpatialSource::from_registry_defaults(self.registry),
            SpatialSource::from_entry,
        );
        let (rx, ry) = source.cell();
        spatial_gain(
            facts,
            source.screen_x,
            source.screen_y,
            self.listener,
            self.shrouded(rx, ry),
        )
    }

    /// Whether a sound starting at `source` is a loud explosion, wreck or
    /// crash the player sees, which Distance Sound lets carry past its
    /// `Range=`. A hidden one keeps the original's reach, so it never gives a
    /// fight away.
    fn seen_blast(
        &self,
        names: Option<&crate::rules::ruleset::SoundNames>,
        sound_id: &str,
        source: Option<crate::audio::events::SoundSource>,
    ) -> bool {
        self.listener.distance_sound
            && names.is_some_and(|names| names.is_blast(sound_id))
            && self
                .registry
                .get(sound_id)
                .is_some_and(crate::audio::sfx::blast_carries)
            && source.is_some_and(|source| {
                let (rx, ry) = source.cell();
                self.in_sight(rx, ry)
            })
    }

    /// The gain a sound starts with.
    fn starting_gain_for(
        &self,
        names: Option<&crate::rules::ruleset::SoundNames>,
        sound_id: &str,
        source: Option<crate::audio::events::SoundSource>,
    ) -> Option<crate::audio::sfx::SpatialGain> {
        self.blast_gain_for(sound_id, source, self.seen_blast(names, sound_id, source))
    }

    /// The gain of the sound `owner` has playing, moved to `source`. A blast
    /// carries on as it started.
    fn playing_gain_for(
        &self,
        sfx: &mut crate::audio::sfx::SfxPlayer,
        owner: u64,
        source: crate::audio::events::SoundSource,
    ) -> Option<crate::audio::sfx::SpatialGain> {
        let seen_blast = sfx.is_seen_blast(owner);
        self.blast_gain_for(sfx.handle_sound_id(owner)?, Some(source), seen_blast)
    }

    /// [`Self::gain_for`] for a cue only the player hears, about something of
    /// their own: the original's, at any zoom.
    fn own_cue_gain_for(
        &self,
        sound_id: &str,
        source: Option<crate::audio::events::SoundSource>,
    ) -> Option<crate::audio::sfx::SpatialGain> {
        self.gain_for(sound_id, source)
            .map(|gain| crate::audio::sfx::SpatialGain {
                distance: None,
                ..gain
            })
    }

    /// [`Self::gain_for`] a sound that may have started as a
    /// [`Self::seen_blast`].
    fn blast_gain_for(
        &self,
        sound_id: &str,
        source: Option<crate::audio::events::SoundSource>,
        seen_blast: bool,
    ) -> Option<crate::audio::sfx::SpatialGain> {
        let gain = self.gain_for(sound_id, source);
        if !(seen_blast && self.listener.distance_sound) {
            return gain;
        }
        let (Some(source), Some(entry)) = (source, self.registry.get(sound_id)) else {
            return gain;
        };
        crate::audio::sfx::blast_gain(
            gain,
            crate::audio::sfx::SpatialSource::from_entry(entry),
            source.screen_x,
            source.screen_y,
            self.listener,
        )
    }
}

impl SoundPlaybackInputs<'_> {
    fn spatial_context<'s>(
        &'s self,
        sim: Option<crate::sim::world::ClientWorld<'s>>,
        local_owner: Option<&str>,
    ) -> SoundSpatialContext<'s> {
        SoundSpatialContext::new(self.catalog.sounds(), &self.listener, sim, local_owner)
    }

    /// Foot4DADF0 reaches750D40 before Scatter and later callbacks. Use
    /// that coordinate and the existing handle, including a kept sound.
    pub fn update_looping_sound(
        &self,
        sfx: &mut crate::audio::sfx::SfxPlayer,
        sim: crate::sim::world::ClientWorld<'_>,
        local_owner: Option<&str>,
        owner: u64,
        world: crate::sim::anim_class::AnimWorldCoord,
    ) {
        if sfx.handle_sound_id(owner).is_none() {
            return;
        }
        let source = crate::app::match_runtime::sound_dispatch::anim_world_sound_source(world);
        let gain = self
            .spatial_context(Some(sim), local_owner)
            .playing_gain_for(sfx, owner, source);
        sfx.update_looping_sound(owner, gain, self.catalog.sounds());
    }

    /// Consume ordered requests through the sole SFX owner. Periodic voice,
    /// positional-owner and bomb maintenance stay in the frame-tail drain.
    pub fn consume(
        &self,
        sfx: &mut crate::audio::sfx::SfxPlayer,
        events: &[crate::audio::events::GameSoundEvent],
        sim: Option<crate::sim::world::ClientWorld<'_>>,
        names: Option<&crate::rules::ruleset::SoundNames>,
        local_owner: Option<&str>,
    ) {
        use crate::audio::events::GameSoundEvent;
        use crate::audio::sfx::SpatialGain;

        let registry = self.catalog.sounds();
        let audio_indices = self.catalog.index();
        let eva_registry = self.catalog.eva();
        let assets = self.assets;
        let spatial = self.spatial_context(sim, local_owner);
        // RulesClass::ReadAudioVisual @ 0x006691E0 (CloakSound) and
        // ObjectTypeClass::ReadINI @ 0x005F93B5 (CrushSound) store only the
        // VocClass::FindByName @ 0x007514D0 result, and PlayAtPos 0x00750920
        // indexes the same catalog. An invalid name is silent; it must not
        // enter the generic raw audio-bag fallback.
        let play_voc =
            |sfx: &mut crate::audio::sfx::SfxPlayer, sound_id: &str, gain: Option<SpatialGain>| {
                if registry.get(sound_id).is_some()
                    && let Some(gain) = gain
                {
                    sfx.play_registered_sound_spatial(sound_id, gain, registry);
                }
            };
        for event in events {
            let resolved;
            let event = if matches!(event, GameSoundEvent::TriggerAudio { .. }) {
                let Some(value) = event.resolve_trigger_audio(registry, eva_registry) else {
                    continue;
                };
                resolved = value;
                &resolved
            } else {
                event
            };
            // The event's sound by name, as its rules' table holds it.
            let sound_id = event.sound_id(names);
            let gain_for = |sound_id: &str, source| {
                if event.is_own_cue() {
                    spatial.own_cue_gain_for(sound_id, source)
                } else {
                    spatial.starting_gain_for(names, sound_id, source)
                }
            };
            match event {
                GameSoundEvent::TriggerAudio { .. } => continue,
                GameSoundEvent::UnitVoiceVisit { owner } => sfx.visit_unit_voice(*owner, registry),
                GameSoundEvent::UnitVoiceDestroyed { owner } => sfx.destroy_unit_voice(*owner),
                GameSoundEvent::UnitVoiceMoved { from, to } => sfx.move_unit_voice(*from, *to),
                // Unit acknowledgement lines — always full volume (non-positional).
                // `TechnoClass::Queue_Voice @ 0x00708D90` only latches the line on
                // the speaking object. Only an actual reached Techno6F9EBB
                // effect above visits that latch, in the simulation's live order.
                GameSoundEvent::UnitSelected { speaker_id, .. }
                | GameSoundEvent::UnitMoveOrder { speaker_id, .. }
                | GameSoundEvent::UnitAttackOrder { speaker_id, .. }
                | GameSoundEvent::UnitVoiceRequested { speaker_id, .. } => {
                    sfx.queue_unit_voice(*speaker_id, sound_id);
                }
                // `VoxClass::PlayEVA @ 0x00752700`: routing (pending slot, the
                // QUEUE FIFOs, critical/interrupt lists), the same-type duplicate
                // rule and the 500 ms gap all come from the entry and the
                // `VoxClass` state in `sfx` — see `audio::vox`.
                GameSoundEvent::Eva {
                    event: eva_event,
                    type_override,
                } => {
                    let _ = sfx.play_eva(
                        eva_event,
                        *type_override,
                        eva_registry,
                        assets,
                        audio_indices,
                    );
                }
                GameSoundEvent::TriggerEva { index } => {
                    let _ = sfx.queue_eva(
                        *index,
                        Some(crate::rules::sound_ini::EvaType::Interrupt),
                        None,
                        eva_registry,
                        assets,
                        audio_indices,
                    );
                }
                GameSoundEvent::VocIndex { index } => {
                    if let Some(entry) = registry.entry_by_index(*index) {
                        play_voc(sfx, &entry.id, Some(SpatialGain::CENTRED_FULL));
                    }
                }
                GameSoundEvent::EvaRemove { event: eva_event } => {
                    sfx.remove_eva(eva_event, eva_registry);
                }
                // UI events — always full volume (non-positional).
                GameSoundEvent::UiSound { .. } => {
                    sfx.play_sound(sound_id, registry);
                }
                // `CreditsClass::Draw @ 0x004A2519`: `PUSH 0x3f000000` — the
                // credit tick is the one UI cue native plays at half volume,
                // centred (`EDX = 0x2000`).
                GameSoundEvent::CreditTick { .. } => {
                    sfx.play_sound_with_volume(sound_id, 0.5, registry);
                }
                GameSoundEvent::AnimationStarted {
                    anim_id, source, ..
                } => match gain_for(sound_id, *source) {
                    Some(gain) => {
                        sfx.play_animation_sound_spatial(*anim_id, sound_id, gain, registry);
                    }
                    None => sfx.bind_inaudible_animation_sound(*anim_id, sound_id, registry),
                },
                GameSoundEvent::AnimationReleased { anim_id } => {
                    sfx.release_animation_sound(*anim_id);
                }
                GameSoundEvent::AnimationDetached { anim_id } => {
                    sfx.detach_animation_sound(*anim_id);
                }
                GameSoundEvent::AnimationStopped {
                    anim_id, source, ..
                } => {
                    sfx.stop_animation_sound(*anim_id);
                    if !sound_id.is_empty()
                        && let Some(gain) = gain_for(sound_id, *source)
                    {
                        sfx.play_sound_spatial(sound_id, gain, registry);
                    }
                }
                GameSoundEvent::CloakSound { source, .. }
                | GameSoundEvent::WallCrushed { source, .. }
                | GameSoundEvent::VocAt { source, .. } => {
                    play_voc(sfx, sound_id, gain_for(sound_id, *source));
                }
                GameSoundEvent::OwnCue { source, .. } => {
                    play_voc(sfx, sound_id, gain_for(sound_id, Some(*source)));
                }
                GameSoundEvent::VocAtCoord {
                    coordinate,
                    flags,
                    source,
                    ..
                } => {
                    sfx.play_sound_at_coord(
                        sound_id,
                        *coordinate,
                        *flags,
                        *source,
                        gain_for(sound_id, Some(*source)),
                        registry,
                    );
                }
                GameSoundEvent::VocStopAtCoord { coordinate, flags } => {
                    sfx.stop_sound_at_coord(*coordinate, *flags);
                }
                GameSoundEvent::BaseUnderAttackSfx { .. } => {
                    // `0x004F95BF MOV EDX,0x2000` / `0x004F95C4 PUSH 0x3F800000`:
                    // pan centred, volume 1.0f, no handle — an ordinary pooled
                    // event, not a voice. `RulesClass::ReadAudioVisual` keeps only
                    // the `VocClass::FindByName` result, so an unregistered name
                    // must not reach the raw audio-bag path.
                    if registry.get(sound_id).is_none() {
                        continue;
                    }
                    sfx.play_registered_sound_spatial(
                        sound_id,
                        SpatialGain::CENTRED_FULL,
                        registry,
                    );
                }
                GameSoundEvent::SuperWeaponActivated {
                    source, eva_event, ..
                } => {
                    // `RulesClass::ReadAudioVisual @ 0x006691E0` and
                    // `SuperWeaponTypeClass::ReadINI @ 0x006CEBE5` both store only
                    // the `VocClass::FindByName @ 0x007514D0` result, so a name
                    // that is not a registered Voc is silence in gamemd and must
                    // not reach the raw audio-bag fallback.
                    if !sound_id.is_empty() && registry.get(sound_id).is_some() {
                        match source {
                            // A one-shot `VocClass::PlayAt @ 0x007509E0` at
                            // the target coordinate. Launch's 750E20 cues
                            // arrive as `VocAtCoord`.
                            Some(source) => {
                                if let Some(gain) = gain_for(sound_id, Some(*source)) {
                                    let _ =
                                        sfx.play_registered_sound_spatial(sound_id, gain, registry);
                                }
                            }
                            // `StormSound` only: `LightningStorm::Start` calls
                            // `VocClass::PlayAtPos @ 0x00750920` with pan `0x2000`
                            // and volume `1.0f` (`0x0053A03A`/`0x0053A03F`).
                            None => {
                                let _ = sfx.play_registered_sound_spatial(
                                    sound_id,
                                    SpatialGain::CENTRED_FULL,
                                    registry,
                                );
                            }
                        }
                    }
                    // `VoxClass::PlayEVA(name, -1)` at every `SuperClass::Launch`
                    // site: the entry's own `Type=`/`Priority=` route it.
                    if let Some(eva_event) = eva_event.as_deref().filter(|s| !s.is_empty()) {
                        let _ = sfx.play_eva(eva_event, None, eva_registry, assets, audio_indices);
                    }
                }
                GameSoundEvent::BridgeRepaired {
                    source, eva_event, ..
                } => {
                    if !sound_id.is_empty()
                        && let Some(gain) = gain_for(sound_id, *source)
                    {
                        sfx.play_sound_spatial(sound_id, gain, registry);
                    }
                    if let Some(eva_event) = eva_event.as_deref().filter(|s| !s.is_empty()) {
                        let _ = sfx.play_eva(eva_event, None, eva_registry, assets, audio_indices);
                    }
                }
                // Spatial events — distance volume and pan from the sound's
                // Range/Type/MinVolume against the tactical view.
                _ => {
                    if let Some(gain) = gain_for(sound_id, event.source()) {
                        sfx.play_sound_spatial(sound_id, gain, registry);
                    }
                }
            }
        }
    }
}

/// Run the power bar's AnimationTick 63FEA0 for each of this pass's Sidebar
/// Action `visits` ([`super::sidebar_gadgets::sidebar_action_visits`]).
pub fn update_power_bar_anim(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    settings: &RetailOptionsProfile,
    wall_ms: u64,
    visits: u64,
) {
    let owner_name = preferred_local_owner_name(&match_state.sim_runtime);
    let bar_height_px = power_bar_budget_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    // The theoretical total walks the house's buildings: the frame's answer.
    match_state
        .match_presentation
        .ensure_frame(&mut match_state.sim_runtime);

    let frame = match_state
        .match_presentation
        .frame(&match_state.sim_runtime);
    let anim = match_state.match_presentation.sidebar_mut().power_bar_anim_mut();
    match (
        match_state.sim_runtime.presentation(),
        frame.as_deref(),
        owner_name.as_deref(),
    ) {
        (Some(runtime), Some(frame), Some(owner)) => {
            let sim = &runtime.simulation;
            let rules = &runtime.resources.rules;
            let theoretical_total = || frame.scene.ui.theoretical_power();
            anim.fit_strip(bar_height_px, theoretical_total);
            let (produced, drained) = production::power_balance_for_owner(sim, rules, owner);
            for _ in 0..visits {
                anim.update(produced, drained, theoretical_total, wall_ms);
                if !anim.in_motion() {
                    break;
                }
            }
        }
        _ => {
            anim.fit_strip(bar_height_px, || 0);
            for _ in 0..visits {
                anim.update(0, 0, || 0, wall_ms);
                if !anim.in_motion() {
                    break;
                }
            }
        }
    }
}

/// Current Sidebar geometry, shared by ordinary AI and saved NoInit before
/// its first draw. The retained native band counts are never clamped to it.
pub fn power_bar_budget_px(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> i32 {
    let layout = crate::app::presentation::sidebar_render::current_sidebar_layout(
        platform,
        renderer,
        screen,
        presentation,
        settings,
    );
    // 63FB20: segment budget is (native strip height + 3) / 3.
    layout.cameo_grid_height() as i32 + 3
}

/// House508DF0 -> Radar656BE0 -> Voc750920: centred, volume 1, NULL
/// handle. Both one-shots survive a reversal independently of the movie loop.
fn radar_availability_sound(
    rules: &crate::rules::ruleset::RuleSet,
    cue: crate::render::radar::anim::RadarAvailabilityCue,
) -> Option<crate::audio::events::GameSoundEvent> {
    use crate::render::radar::anim::RadarAvailabilityCue;
    let sound = match cue {
        RadarAvailabilityCue::On => &rules.general.radar_on,
        RadarAvailabilityCue::Off => &rules.general.radar_off,
    };
    sound
        .as_deref()
        .map(|sound_id| crate::audio::events::GameSoundEvent::VocAt {
            sound_id: rules.sound_name(sound_id),
            source: None,
        })
}

/// Whether the local player's House has the tactical radar.
pub fn local_has_radar(
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> bool {
    crate::app::match_runtime::tactical_queries::local_has_radar_for(
        &match_state.sim_runtime,
        rules,
    )
}

/// The client half of `RadarClass::SetTacticalMapAvailable @ 0x00656DF0`,
/// for both frame paths (`FrameClientBoundary`, `DeferredClientEffects`)
/// and a watcher's view change: store the local radar's availability; on a
/// change the housing opens or closes (`Radar656BE0`), the radar's movie
/// loop ends (`0x00656C0E`, `0x00656C4E`) and the RadarOn or RadarOff
/// one-shot comes back for the caller to play in its own sound order. The
/// housing's equality guard (`0x00656DF8..0x00656E02`) returns nothing for
/// an availability already delivered.
pub fn set_tactical_radar(
    has_radar: &mut bool,
    radar_anim: Option<&mut crate::render::radar::anim::RadarAnimState>,
    sfx: Option<&mut crate::audio::sfx::SfxPlayer>,
    rules: &crate::rules::ruleset::RuleSet,
    available: bool,
) -> Option<crate::audio::events::GameSoundEvent> {
    *has_radar = available;
    let cue = radar_anim?.set_has_radar(available)?;
    if let Some(sfx) = sfx {
        crate::app::radar_movie::end_radar_sound_loop_with(sfx);
    }
    radar_availability_sound(rules, cue)
}

/// [`set_tactical_radar`] on the app's own owners, with the cue queued for
/// the pass's sound drain: a threaded frame's recorded change, and a
/// watcher's new view, whose House's radar no House update reports.
pub fn set_local_tactical_radar(
    match_state: &mut PresentationMatchMut<'_>,
    sfx_player: &mut Option<SfxPlayer>,
    available: bool,
) {
    let Some(rt) = match_state.sim_runtime.runtime() else {
        return;
    };
    let available = available
        || rt.simulation.session().replay_observer()
        || rt.simulation.session().watcher_observes();
    let presentation = &mut match_state.match_presentation;
    let (has_radar, radar_anim) = presentation.radar_mut().tactical_radar_parts_mut();
    if let Some(sound) = set_tactical_radar(
        has_radar,
        radar_anim,
        sfx_player.as_mut(),
        &rt.resources.rules,
        available,
    ) {
        match_state.match_audio.sound_events_mut().push(sound);
    }
}

/// Maintain persistent looping-sound and unit-voice handle state while a
/// watcher fast-forwards through history with audio muted.
///
/// One-shot sounds, EVA announcements and radar pings are dropped without
/// decoding audio or capturing a presentation frame (`ensure_frame`), while
/// uncounted loops (`AnimationStarted`, `ObjectSoundStarted`, `GattlingLoop`,
/// loopable `VocAtCoord`, and loopable `TriggerAudio` including numeric sound
/// slots) are silently bound via `bind_inaudible_*` and their
/// stop/release/detach/move/destroy transitions are applied in order. When
/// catch-up finishes and normal playback resumes, every surviving ambient,
/// building working sound or movement loop immediately starts at live spatial
/// volume, and any loop that ended mid-catch-up stays stopped.
pub fn sync_catch_up_looping_sounds(
    events: &[crate::sim::world::SimSoundEvent],
    sim: crate::sim::world::ClientWorld<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
) {
    let (Some(sfx), Some(catalog)) = (sfx_player.as_mut(), process_assets.audio_catalog()) else {
        return;
    };
    sync_catch_up_looping_sounds_with_registry(events, sim, rules, catalog.sounds(), sfx);
}

fn sync_catch_up_looping_sounds_with_registry(
    events: &[crate::sim::world::SimSoundEvent],
    sim: crate::sim::world::ClientWorld<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    registry: &crate::rules::sound_ini::SoundRegistry,
    sfx: &mut SfxPlayer,
) {
    use crate::audio::events::SoundSource;
    use crate::sim::world::{SimSoundEvent, TriggerSoundTarget};

    let names = Some(rules.sound_names());
    for event in events {
        match event {
            SimSoundEvent::AnimationStarted {
                anim_id, sound_id, ..
            } => {
                let name = sound_id.resolve(names).unwrap_or_default();
                if !name.is_empty() {
                    sfx.bind_inaudible_animation_sound(*anim_id, name, registry);
                }
            }
            SimSoundEvent::ObjectSoundStarted {
                owner, sound_id, ..
            } => {
                let name = sim.interner().resolve(*sound_id);
                if !name.is_empty() {
                    sfx.bind_inaudible_animation_sound(*owner, name, registry);
                }
            }
            SimSoundEvent::GattlingLoop {
                owner, sound_id, ..
            } => {
                let name = sound_id.resolve(names).unwrap_or_default();
                if !name.is_empty() {
                    sfx.bind_inaudible_animation_sound(*owner, name, registry);
                }
            }
            SimSoundEvent::AnimationStopped { anim_id, .. } => {
                sfx.stop_animation_sound(*anim_id);
            }
            SimSoundEvent::GattlingLoopStop { owner } => {
                sfx.stop_animation_sound(*owner);
            }
            SimSoundEvent::GattlingLoopRelease { owner }
            | SimSoundEvent::ObjectSoundReleased { owner } => {
                sfx.release_animation_sound(*owner);
            }
            SimSoundEvent::ObjectSoundDetached { owner } => {
                sfx.detach_animation_sound(*owner);
            }
            SimSoundEvent::VocAtCoord {
                sound_id,
                coordinate,
                flags,
            } => {
                let name = sound_id.resolve(names).unwrap_or_default();
                if !name.is_empty() {
                    let coord = [coordinate.x, coordinate.y, coordinate.z];
                    sfx.bind_inaudible_coord_loop(
                        name,
                        coord,
                        *flags,
                        SoundSource::from_coordinate(coord),
                        registry,
                    );
                }
            }
            SimSoundEvent::TriggerAudio { reference, target } => {
                if matches!(target, TriggerSoundTarget::Eva) {
                    continue;
                }
                let Some(name) = reference.sound(registry) else {
                    if let TriggerSoundTarget::Object { owner, .. } = target {
                        sfx.stop_animation_sound(*owner);
                    }
                    continue;
                };
                match target {
                    TriggerSoundTarget::Coordinate { coordinate, flags } => {
                        let coord = [coordinate.x, coordinate.y, coordinate.z];
                        sfx.bind_inaudible_coord_loop(
                            name,
                            coord,
                            *flags,
                            SoundSource::from_coordinate(coord),
                            registry,
                        );
                    }
                    TriggerSoundTarget::Object { owner, .. } => {
                        sfx.bind_inaudible_animation_sound(*owner, name, registry);
                    }
                    TriggerSoundTarget::Centered | TriggerSoundTarget::Eva => {}
                }
            }
            SimSoundEvent::VocStopAtCoord { coordinate, flags } => {
                sfx.stop_sound_at_coord([coordinate.x, coordinate.y, coordinate.z], *flags);
            }
            SimSoundEvent::UnitVoiceDestroyed { owner } => {
                sfx.destroy_unit_voice(*owner);
            }
            SimSoundEvent::UnitVoiceMoved { from, to } => {
                sfx.move_unit_voice(*from, *to);
            }
            _ => {}
        }
    }
}

/// Drain pending sound events from the queue and play them through the SFX player.
///
/// Voice events (VoiceSelect, VoiceMove, VoiceAttack, VoiceCapture, ...) are
/// latched per speaking object and visited at reached Techno AI heads — see
/// [`crate::audio::voice_queue`] — so a repeated click drops the second line
/// instead of restarting the first mid-word. All other sounds go to the SFX
/// pool.
///
/// Positional cues go through `VocClass::CalcVolumeAndPan @ 0x00750AC0`
/// (`audio::sfx::spatial_gain`) against the tactical view rect — the native
/// listener is the tactical view (`0x00886FA8`/`0x00886FAC`), never the whole
/// window — with the local player's shroud standing in for the cell flags
/// `CellClass+0x12C & 0x18`.
///
/// Zoom is VERA-internal (gamemd has none). Sound positions are world pixels
/// and the viewport size is device pixels, so the listener carries the zoom
/// and `SpatialListener::view_extent` converts the rect into the world frame
/// the positions already use — see that method for why the world frame is the
/// side that is scaled.
pub fn drain_sound_events(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &RetailOptionsProfile,
) {
    drain_sound_events_inner(
        platform,
        renderer,
        screen,
        match_state,
        process_assets,
        sfx_player,
        settings,
        true,
    );
}

/// Admit pending input effects before the frame's derived voice-interest
/// view. This does not redrive positional owners.
pub fn drain_pending_sound_events(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &RetailOptionsProfile,
) {
    drain_sound_events_inner(
        platform,
        renderer,
        screen,
        match_state,
        process_assets,
        sfx_player,
        settings,
        false,
    );
}

fn drain_sound_events_inner(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &RetailOptionsProfile,
    redrive_owners: bool,
) {
    use crate::audio::sfx::{SpatialSource, spatial_gain};

    let events = match_state.match_audio.sound_events_mut().drain();
    let listener = sound_listener(platform, renderer, screen, match_state.as_view(), settings);
    let local_owner = preferred_local_owner_name(match_state.sim_runtime);
    // The bombs' and owners' coordinates are the frame's
    // (`presentation::frame`).
    match_state
        .match_presentation
        .ensure_frame(match_state.sim_runtime);
    let runtime = match_state.sim_runtime.presentation();
    let sim = runtime.map(|rt| rt.simulation.client_world());
    // The queue's sounds name the match rules' table: every producer runs
    // in the match ([`crate::rules::ruleset::SoundNames`]).
    let names = runtime.map(|rt| rt.resources.rules.sound_names());
    let frame = match_state
        .match_presentation
        .frame(&match_state.sim_runtime);
    let frame = frame.as_deref();
    let (Some(sfx), Some(assets), Some(catalog)) = (
        sfx_player,
        process_assets.manager(),
        process_assets.audio_catalog(),
    ) else {
        return;
    };
    let registry = catalog.sounds();

    // The EVA queue's dequeue is not driven here. `VoxClass::PlayNextQueued
    // @ 0x00752760` has three callers: the gated audio service (`0x00406FC1`),
    // admission (`0x0075257A`) and `PumpAndCheckActive` (`0x007529E0`), which
    // the blocking waits call. RESIDUAL: its radar caller (`0x00657A0C`, on the
    // draw where a queued sidebar clip starts or ends) is not ported; a line
    // queued on that frame starts up to one 33 ms service pass later.
    let inputs = SoundPlaybackInputs {
        assets,
        catalog,
        listener,
    };
    inputs.consume(sfx, &events, sim, names, local_owner.as_deref());
    let spatial = inputs.spatial_context(sim, local_owner.as_deref());
    let shrouded = |rx, ry| spatial.shrouded(rx, ry);

    // `BombListClass::UpdateAll @ 0x00438BF0`'s ticking pass
    // (0x00438C6C..0x00438CFE): a carrier out of limbo starts
    // the cue retained at attach (0x00438EFD) at its Location for every player
    // (`VocClass::PlayAt` with the bomb's own handle, 0x00438CCA), then re-drives it
    // (0x00438CF8). The ordered events hard-stop it in limbo and detach it on
    // defuse/detonation. Here a carrier without a bound handle starts its cue;
    // the owner loop below re-drives it through `bomb_ticking_coord`.
    // `BombClass::Load @ 0x00438B40` retains that cue. The ticking pass reads
    // it at 0x00438C7C and skips -1 at 0x00438C7F.
    if let Some(frame) = frame {
        for tick in frame.scene.ui.bomb_ticks() {
            let owner = tick.owner;
            if sfx.loop_handle_sound_id(owner).is_some() {
                continue;
            }
            let Some(sound_id) = tick
                .sound
                .as_deref()
                .filter(|sound_id| registry.get(sound_id).is_some())
            else {
                continue;
            };
            let Some(world) = tick.coord else {
                continue;
            };
            let (rx, ry, sub_x, sub_y, _) = world.to_cell_sub_z();
            let (screen_x, screen_y) =
                crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, world.z);
            let facts = registry.get(sound_id).map_or_else(
                || SpatialSource::from_registry_defaults(registry),
                SpatialSource::from_entry,
            );
            if let Some(gain) = spatial_gain(facts, screen_x, screen_y, &listener, shrouded(rx, ry))
            {
                sfx.play_animation_sound_spatial(owner, sound_id, gain, registry);
            }
        }
    }

    if !redrive_owners {
        return;
    }

    // `AnimClass::UpdateLoopingSound @ 0x00750D40` from the owner's side.
    // Native's owner calls it on every one of its own updates with its
    // current coordinate: a positive volume re-drives `SoundEvent::SetVolume`
    // and `SetPan` and re-points the handle, and a volume that has fallen to
    // zero calls `SoundEvent::Stop` while the handle keeps its sound — which
    // silences a sustained cue whose object has driven out of earshot and
    // starts it again when the object comes back (or after a `Limit=` kill).
    // `SoundEvent::UpdateState @ 0x004057DC` reaps a stopped event on its next
    // pass because the owner no longer names it.
    for owner in sfx.looping_owners() {
        let Some(frame) = frame else {
            sfx.stop_animation_sound(owner);
            continue;
        };
        // Techno6FA04F updates the turret handle at its reached AI visit.
        // A tail poll could restart it after a later Stop/Release boundary.
        if crate::sim::world::turret_rotate_sound_techno(owner).is_some() {
            continue;
        }
        // `ObjectClass::AI` replays an object's `+0x3C`/`+0x50` handles with
        // `VocClass::PlayAt` on each visit (the sim's `AnimationStarted`);
        // 750D40 never runs on them.
        if let Some(object) = crate::sim::world::object_sound_object(owner) {
            if !frame.sound_object_stands(object) {
                sfx.stop_animation_sound(owner);
            }
            continue;
        }
        // Building43FC34 already updated +6B4 on its unchanged operational
        // branch, before later C4/destructor callbacks. Changed edges only
        // Detach/Play; neither branch admits a final-position update here.
        if crate::sim::world::working_sound_building(owner).is_some() {
            continue;
        }
        // Techno6F9EA8 and Foot4DADF0 re-drive their handles at the actual
        // AI visit. A tail poll could overwrite that position or restart a
        // loop after a later callback. Turret and Anim stay separate.
        if crate::sim::combat::gattling::gattling_sound_techno(owner).is_some()
            || frame.object(owner).is_some_and(|entity| {
                use crate::map::entities::EntityCategory::{Aircraft, Infantry, Unit};
                matches!(entity.category(), Unit | Infantry | Aircraft)
            })
        {
            continue;
        }
        let Some(world) = frame
            .scene
            .ui
            .sound_owner_coord(owner)
            .or_else(|| frame.anim_coord(owner))
        else {
            // The owner object is gone. Native's `ObjectClass` uninit path
            // releases or stops its handle before the pointer can dangle.
            // Anim Destroy emits release, removing the owner handle while
            // leaving one-shot Reports playing; MoveSound emits stop. Those
            // handled owners never enter this fallback.
            sfx.stop_animation_sound(owner);
            continue;
        };
        let (rx, ry, sub_x, sub_y, _) = world.to_cell_sub_z();
        let (screen_x, screen_y) =
            crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, world.z);
        // An explosion's handle stays bound while its animation plays, so one
        // that carries is placed here as it was at its start.
        let source = crate::audio::events::SoundSource::new((screen_x, screen_y), (rx, ry));
        let gain = spatial.playing_gain_for(sfx, owner, source);
        sfx.update_looping_sound(owner, gain, registry);
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    /// Either ground bit keeps a SHROUD cue audible, even where the shroud
    /// knowledge is closed; none, or the null cell, silences it.
    #[test]
    fn shroud_cues_follow_the_cell_ground_bits() {
        let owner = crate::sim::intern::test_intern("Americans");
        let mut fog = crate::sim::vision::FogState::new(32, 32);
        assert!(shroud_cell_silences(&fog, owner, 5, 5));
        fog.set_ground_bits_for_test(owner, 5, 5, 0x10);
        assert!(!shroud_cell_silences(&fog, owner, 5, 5));
        fog.set_ground_bits_for_test(owner, 0, 0, 0x18);
        assert!(shroud_cell_silences(&fog, owner, 0, 0));
    }

    #[test]
    fn observer_views_do_not_silence_shrouded_building_sounds() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::sound_ini::SoundRegistry;
        use crate::sim::house_state::HouseState;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::world::Simulation;

        let registry = SoundRegistry::from_ini(&IniFile::empty());
        let listener = crate::audio::sfx::SpatialListener {
            tactical_width: 800,
            tactical_height: 600,
            origin_x: 0.0,
            origin_y: 0.0,
            zoom: 1.0,
            distance_sound: false,
        };
        let mut sim = Simulation::with_seed(77);
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
        let player = sim.intern("Americans");
        let observer = sim.intern("Observer");
        sim.register_house(HouseState::new(player, 0, Some(player), true, 0, 10));
        sim.register_house(HouseState::new(observer, 1, Some(observer), true, 0, 10));
        sim.session_mut_for_test()
            .install_observer_houses_for_test(vec![observer]);

        // Unexplored cell is shrouded for a living player.
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(player));
        let ctx = SoundSpatialContext::new(
            &registry,
            &listener,
            Some(sim.client_world()),
            Some("Americans"),
        );
        assert!(ctx.shrouded(5, 5));

        // Seated observer house is never silenced by shroud.
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(observer));
        let ctx = SoundSpatialContext::new(
            &registry,
            &listener,
            Some(sim.client_world()),
            Some("Observer"),
        );
        assert!(!ctx.shrouded(5, 5));

        // Replay observer view keeps the recorded player's house, yet never
        // silences `Type=shroud` building sounds.
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(player));
        sim.set_replay_observer(true);
        let ctx = SoundSpatialContext::new(
            &registry,
            &listener,
            Some(sim.client_world()),
            Some("Americans"),
        );
        assert!(!ctx.shrouded(5, 5));
        sim.set_replay_observer(false);

        // Live watcher (LAN/online) in observer sidebar view (`observe`) is
        // not silenced, while following a shrouded player (`follow_house`)
        // restores shroud.
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Lan);
        sim.install_watcher();
        assert!(sim.observe());
        let ctx = SoundSpatialContext::new(
            &registry,
            &listener,
            Some(sim.client_world()),
            Some("Americans"),
        );
        assert!(!ctx.shrouded(5, 5));
        assert!(sim.follow_house(player));
        let ctx = SoundSpatialContext::new(
            &registry,
            &listener,
            Some(sim.client_world()),
            Some("Americans"),
        );
        assert!(ctx.shrouded(5, 5));
    }

    /// The sounds the tests of Distance Sound play.
    const SOUNDS: &str = "[SoundList]\n0=Blast\n1=Charge\n2=Wreck\n3=Click\n\
        [Blast]\nSounds=blast\nRange=10\n[Charge]\nSounds=charge\nRange=10\n\
        [Wreck]\nSounds=wreck\nRange=10\n[Click]\nSounds=click\nRange=10\n";

    /// Rules where a hit plays `Blast` and a tank dies with `Wreck`. `Charge`
    /// is an animation's too, but no explosion's.
    fn blast_rules() -> crate::rules::ruleset::RuleSet {
        use crate::rules::ini_parser::IniFile;

        let art = IniFile::from_str("[BOOM]\nReport=Blast\n[COIL]\nReport=Charge\n");
        let mut rules =
            crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
                &IniFile::from_str(
                    "[Animations]\n0=BOOM\n1=COIL\n[Warheads]\n0=HE\n[HE]\nAnimList=BOOM\n\
                     [VehicleTypes]\n0=TANK\n[TANK]\nDieSound=Wreck\n",
                ),
                &art,
                &["Blast", "Charge", "Wreck"],
            )
            .expect("fixture rules");
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    }

    fn view(zoom: f32, distance_sound: bool) -> crate::audio::sfx::SpatialListener {
        crate::audio::sfx::SpatialListener {
            tactical_width: 800,
            tactical_height: 600,
            origin_x: 0.0,
            origin_y: 0.0,
            zoom,
            distance_sound,
        }
    }

    /// The events of a match on their way to the player. A sound of the
    /// battle hears the distance, and past its range only a blast is left of
    /// it. One for the player alone, or with no place on the map, is the
    /// original's.
    #[test]
    fn only_the_battle_hears_the_distance() {
        use crate::app::process_assets::ProcessAssets;
        use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
        use crate::audio::events::{GameSoundEvent, SoundSource};
        use crate::audio::sfx::SfxPlayer;
        use crate::map::source::test_support::TestDirectory;

        let dir = TestDirectory::new("distance-sound-events");
        dir.write("soundmd.ini", SOUNDS.as_bytes());
        dir.write("rulesmd.ini", b"[General]\nBuildSpeed=.7\n");
        dir.write("artmd.ini", b"[Test]\n");
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let mut process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        process.initialize_sources_if_needed(&assets).unwrap();
        let playback = SoundPlaybackInputs {
            assets: &assets,
            catalog: process.audio_catalog().unwrap(),
            listener: view(1.0, true),
        };
        let Some(mut sfx) = SfxPlayer::new() else {
            return;
        };
        sfx.set_volume(0.0);

        let rules = blast_rules();
        let mut heard = |cells: f32| -> Vec<(String, bool)> {
            let at = SoundSource::new((800.0 + cells * 60.0, 300.0), (5, 5));
            let (name, source) = (|name| rules.sound_name(name), Some(at));
            let events = [
                GameSoundEvent::VocAt {
                    sound_id: name("Charge"),
                    source,
                },
                GameSoundEvent::ChuteSound {
                    sound_id: name("Charge"),
                    source,
                },
                GameSoundEvent::EntityDestroyed {
                    sound_id: name("Wreck"),
                    source,
                },
                GameSoundEvent::OwnCue {
                    sound_id: name("Click"),
                    source: at,
                },
                GameSoundEvent::UnitPromoted {
                    sound_id: name("Click"),
                    source,
                },
                GameSoundEvent::BuildingGarrisonedSfx {
                    sound_id: name("Click"),
                    source,
                },
                GameSoundEvent::UiSound {
                    sound_id: name("Click"),
                },
            ];
            playback.consume(&mut sfx, &events, None, Some(rules.sound_names()), None);
            let heard = sfx.waiting_sounds();
            let heard = heard
                .map(|(sound, distance)| (sound.to_ascii_lowercase(), distance.is_some()))
                .collect();
            sfx.stop_all();
            heard
        };
        let sound = |name: &str, far: bool| (name.to_owned(), far);
        let click = sound("click", false);
        let mut within = vec![
            sound("charge", true),
            sound("charge", true),
            sound("wreck", true),
        ];
        within.extend(vec![click.clone(); 4]);
        assert_eq!(heard(5.0), within);
        assert_eq!(heard(15.0), [sound("wreck", true), click]);
    }

    /// Distance Sound carries an explosion or a wreck only where the player
    /// sees it go up, so it gives nothing away: not behind the fog, not in
    /// unexplored ground, and no other sound anywhere. An observer sees them
    /// all.
    #[test]
    fn only_an_explosion_in_sight_carries() {
        use crate::audio::events::SoundSource;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::sound_ini::SoundRegistry;
        use crate::sim::house_state::HouseState;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::world::Simulation;

        let rules = blast_rules();
        let registry = SoundRegistry::from_ini(&IniFile::from_str(SOUNDS));
        let (on, off) = (view(1.0, true), view(1.0, false));

        let mut sim = Simulation::with_seed(77);
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
        let player = sim.intern("Americans");
        sim.register_house(HouseState::new(player, 0, Some(player), true, 0, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(player));
        let (seen, fogged, unexplored) = ((5, 5), (9, 9), (13, 13));
        sim.fog_mut_for_test()
            .mark_visible_for_owner(player, seen.0, seen.1);
        sim.fog_mut_for_test()
            .set_ground_bits_for_test(player, fogged.0, fogged.1, 0x18);
        assert!(sim.fog().is_cell_revealed(player, fogged.0, fogged.1));

        // Fifteen cells past the edge of the view, beyond the sounds' range.
        let at = |cell| Some(SoundSource::new((800.0 + 15.0 * 60.0, 300.0), cell));
        let carries = |context: &SoundSpatialContext<'_>, sound, cell| {
            let gain = context.starting_gain_for(Some(rules.sound_names()), sound, at(cell));
            gain.is_some()
        };
        let world = Some(sim.client_world());
        let playing = SoundSpatialContext::new(&registry, &on, world, Some("Americans"));
        let original = SoundSpatialContext::new(&registry, &off, world, Some("Americans"));
        for sound in ["Blast", "Wreck"] {
            assert!(carries(&playing, sound, seen), "{sound}");
            assert!(!carries(&playing, sound, fogged), "{sound}");
            assert!(!carries(&playing, sound, unexplored), "{sound}");
            assert!(!carries(&original, sound, seen), "{sound}");
        }
        assert!(!carries(&playing, "Charge", seen));

        // Once seen it carries on, whatever becomes of the sight of its cell;
        // with the setting off again it is the original's.
        let gain = |context: &SoundSpatialContext<'_>, seen_blast| {
            context.blast_gain_for("Blast", at(fogged), seen_blast)
        };
        assert!(gain(&playing, true).is_some());
        assert!(gain(&playing, false).is_none());
        assert!(gain(&original, true).is_none());

        sim.set_replay_observer(true);
        let world = Some(sim.client_world());
        let watching = SoundSpatialContext::new(&registry, &on, world, Some("Americans"));
        assert!(carries(&watching, "Blast", unexplored));
    }

    /// The repair wrench's click and the like fade past the view as the
    /// original's do, and are as clear and loud as the original's at any zoom.
    #[test]
    fn a_cue_for_the_player_alone_keeps_the_originals_sound() {
        use crate::audio::events::SoundSource;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::sound_ini::SoundRegistry;

        let registry = SoundRegistry::from_ini(&IniFile::from_str(SOUNDS));
        let (on, off) = (view(0.5, true), view(0.5, false));
        let on = SoundSpatialContext::new(&registry, &on, None, None);
        let off = SoundSpatialContext::new(&registry, &off, None, None);
        for (x, heard) in [(400.0, true), (1_700.0, true), (5_000.0, false)] {
            let source = SoundSource::new((x, 300.0), (5, 5));
            let original = off.gain_for("Click", Some(source));
            assert_eq!(original.is_some(), heard, "{x}");
            assert_eq!(on.own_cue_gain_for("Click", Some(source)), original, "{x}");
            let battle = on.gain_for("Click", Some(source));
            assert_eq!(battle.and_then(|gain| gain.distance).is_some(), heard);
        }
    }

    #[test]
    fn catch_up_looping_sounds_bind_ambients_and_clear_stopped_loops() {
        use crate::audio::sfx::{SfxPlayer, SpatialGain};
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::rules::sound_ini::{SoundReference, SoundRegistry};
        use crate::sim::anim_class::AnimWorldCoord;
        use crate::sim::components::DriveCoord;
        use crate::sim::world::{SimSoundEvent, Simulation, TriggerSoundTarget};

        let sound_ini = IniFile::from_str(
            "[SoundList]\n\
             0=AmbientLoop\n\
             1=PowerPlantHum\n\
             2=OneShotBoom\n\
             [AmbientLoop]\n\
             Sounds=ambient\n\
             Control=loop\n\
             Loop=0\n\
             [PowerPlantHum]\n\
             Sounds=hum\n\
             Control=loop\n\
             Loop=0\n\
             [OneShotBoom]\n\
             Sounds=boom\n",
        );
        let registry = SoundRegistry::from_ini(&sound_ini);
        let rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
        let mut sim = Simulation::with_seed(9);
        let hum_id = sim.intern("PowerPlantHum");
        let ambient_name = rules.sound_name("AmbientLoop");
        let boom_name = rules.sound_name("OneShotBoom");
        let origin = AnimWorldCoord::from_cell_sub_z(
            0,
            0,
            crate::util::fixed_math::SimFixed::ZERO,
            crate::util::fixed_math::SimFixed::ZERO,
            0,
        );

        let Some(mut sfx) = SfxPlayer::new() else {
            return;
        };
        // Start two building working loops before a mid-match catch-up so we can
        // verify detach and invalid-slot TriggerAudio stop events clear them.
        for owner in [200u64, 201u64] {
            assert!(sfx.play_animation_sound_spatial(
                owner,
                "PowerPlantHum",
                SpatialGain::CENTRED_FULL,
                &registry,
            ));
            assert!(sfx.loop_handle_sound_id(owner).is_some());
        }

        let events = vec![
            SimSoundEvent::AnimationStarted {
                anim_id: 100,
                sound_id: ambient_name,
                world: origin,
            },
            SimSoundEvent::AnimationStarted {
                anim_id: 101,
                sound_id: boom_name,
                world: origin,
            },
            SimSoundEvent::ObjectSoundStarted {
                owner: 102,
                sound_id: hum_id,
                world: origin,
            },
            SimSoundEvent::ObjectSoundDetached { owner: 200 },
            // Numeric sound slot (0 = AmbientLoop) on a trigger waypoint coordinate.
            SimSoundEvent::TriggerAudio {
                reference: SoundReference::Index(0),
                target: TriggerSoundTarget::Coordinate {
                    coordinate: DriveCoord {
                        x: 256,
                        y: 256,
                        z: 0,
                    },
                    flags: 1,
                },
            },
            // Invalid numeric slot on an object target stops the live handle.
            SimSoundEvent::TriggerAudio {
                reference: SoundReference::Index(99),
                target: TriggerSoundTarget::Object {
                    owner: 201,
                    world: origin,
                },
            },
        ];
        sync_catch_up_looping_sounds_with_registry(
            &events,
            sim.client_world(),
            &rules,
            &registry,
            &mut sfx,
        );

        // One-shots are not retained; stopped/detached loops are cleared.
        assert_eq!(sfx.loop_handle_sound_id(101u64), None);
        assert_eq!(sfx.loop_handle_sound_id(200u64), None);
        assert_eq!(sfx.loop_handle_sound_id(201u64), None);
        // Numeric-slot looping trigger sound at a coordinate is retained silently.
        assert_eq!(sfx.coordinate_sound_observation().len(), 1);
        // Surviving map ambient and building working loops are retained silently
        // and immediately become live once normal post-catch-up updates run.
        assert!(sfx.update_looping_sound(100u64, Some(SpatialGain::CENTRED_FULL), &registry));
        assert!(sfx.loop_handle_sound_id(100u64).is_some());
        assert!(sfx.update_looping_sound(102u64, Some(SpatialGain::CENTRED_FULL), &registry));
        assert!(sfx.loop_handle_sound_id(102u64).is_some());
    }
}
