//! Retained radius-light ownership and ordered presentation inputs.
//!
//! Active-retail Building614 owns a nullable LightSource, whose48 active byte
//! changes at explicit lifecycle sites. Ordinary House power changes do not
//! rebuild this state. These runtime caches/outputs never feed gameplay or RNG;
//! Cell sampling and palette ownership remain outside Simulation.
use std::collections::BTreeMap;

use crate::map::lighting::{PointLight, point_light_from_object};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::radiation::{RadSiteId, RadiationLightDelta};
use crate::sim::scenario_session::{ScenarioLightingProfile, ScenarioLightingState};
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::world::Simulation;

/// The palette operation that accompanies a global cell refresh. Native
/// 53AD00 reaches LightConvert556090, whose flag selects the normal or
/// alternate cache; the ambient fade55B4C6 only refreshes cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteUpdate {
    Preserve,
    RestoreNormal,
    Normal([i32; 3]),
    Alternate([i32; 3]),
}

impl PaletteUpdate {
    pub fn from_scenario(state: &ScenarioLightingState) -> Self {
        state
            .alternate_rgb()
            .map_or(Self::RestoreNormal, Self::Alternate)
    }
}

#[derive(Debug, Clone)]
pub enum LightingEvent {
    /// OverlayMark5FD1ED, ObjectParadrop5F5B29 and SquidGrapple629DE5
    /// copy signed Cell+10A into Anim+FC. Sample in this ordered stream,
    /// before a later source/global operation changes the same cell.
    RetainAnimIntensity {
        anim: u64,
        cell: Option<(u16, u16)>,
    },
    Building {
        id: u64,
        source: Option<PointLight>,
    },
    Radiation {
        /// Stable site identity, not the center: Phobos can hold several
        /// independently lit sites on one center.
        site: RadSiteId,
        center: (u16, u16),
        source: Option<PointLight>,
    },
    /// Raw Cell+11B writes change later sampling, without refreshing10A.
    CellLevels {
        cells: Vec<((u16, u16), u8)>,
    },
    /// A global refresh (`ScenarioClass::RecalcLighting @ 0x0053AD00`, the
    /// ambient fade's `UpdateCellLighting @ 0x004AE4C0`): the scenario's
    /// lighting, and the profile whose Ground/Level each cell's refresh reads
    /// at that moment ([`Simulation::lighting_cell_profile`]).
    Global {
        state: ScenarioLightingState,
        cell_profile: ScenarioLightingProfile,
        palette: PaletteUpdate,
        constructor_rgb: Option<[i32; 3]>,
    },
    /// The profile later full relights read, or the RGB a new Convert is
    /// constructed with (`LightConvert555DA0`), changed with no refresh:
    /// cells keep the scalars their last refresh gave them.
    RelightProfile {
        cell_profile: ScenarioLightingProfile,
        constructor_rgb: Option<[i32; 3]>,
    },
}

/// Native saves the light vector whole and reloads it (`0x0067E074`, the
/// factory `0x006BFCCC`), but BuildingClass::Load clears `+0x614`
/// (`0x00454174`): a loaded building's light shines on as an ownerless
/// source that its building's later lifecycle calls never reach.
/// RESIDUAL: VERA saves neither these records nor the outgoing events, and
/// gives every building its light back after a load
/// ([`Simulation::rebuild_lighting_sources_after_load`]). So a lamp saved lit
/// still goes dark when it dies, is sold or loses power, and one saved dark
/// can light again. Seen only after loading a save, at a later change to a
/// lit building's light.
#[derive(Debug, Clone, Default)]
pub struct LightingSources {
    buildings: BTreeMap<u64, PointLight>,
    pending: Vec<LightingEvent>,
}

impl LightingSources {
    /// The live building lights, by building id.
    pub fn buildings(&self) -> &BTreeMap<u64, PointLight> {
        &self.buildings
    }

    /// Outgoing lighting events not yet taken by presentation.
    pub fn pending(&self) -> &[LightingEvent] {
        &self.pending
    }

    /// Queue an outgoing lighting event, in production order.
    pub(crate) fn publish(&mut self, event: LightingEvent) {
        self.pending.push(event);
    }

    /// Apply ordered lighting deltas produced by the radiation subsystem.
    pub fn apply_radiation_deltas(
        &mut self,
        deltas: impl IntoIterator<Item = RadiationLightDelta>,
    ) {
        for delta in deltas {
            self.publish(LightingEvent::Radiation {
                site: delta.site,
                center: delta.center,
                source: delta.source,
            });
        }
    }

    /// Supply a controlled producer history across the core/client test boundary.
    #[cfg(any(test, feature = "test-support"))]
    pub fn publish_for_test(&mut self, event: LightingEvent) {
        self.publish(event);
    }

    /// Drops the events no consumer took.
    pub fn discard_pending(&mut self) {
        self.pending.clear();
    }

    /// Enable (`0x00554A60`) and Deactivate (`0x00554A80`) skip a light
    /// already in that state (`+0x48`). Death (`0x0044264C`), undeploy
    /// (`0x00449F1E`) and sale (`0x0044A20B`) deactivate before the
    /// building's UnInit.
    pub fn set_building_light_active(&mut self, id: u64, active: bool) {
        let Some(source) = self.buildings.get_mut(&id) else {
            return;
        };
        if source.active == active {
            return;
        }
        source.active = active;
        let source = source.clone();
        self.pending.push(LightingEvent::Building {
            id,
            source: Some(source),
        });
    }

    /// Building destructor43BD47 disables, destroys, and clears614. Generic
    /// Limbo is deliberately not used as an invented source-disable callback.
    pub fn destroy_building_light(&mut self, id: u64) {
        if self.buildings.remove(&id).is_some() {
            self.pending
                .push(LightingEvent::Building { id, source: None });
        }
    }

    /// Take the outgoing events, oldest first.
    pub fn take_pending(&mut self) -> Vec<LightingEvent> {
        std::mem::take(&mut self.pending)
    }
}

pub(crate) fn publish_cell_lighting_levels(
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cells: impl IntoIterator<Item = (u16, u16)>,
) {
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let cells = cells
        .into_iter()
        .filter_map(|coord| {
            terrain
                .cell(coord.0, coord.1)
                .map(|cell| (coord, cell.level))
        })
        .collect();
    lighting_sources.publish(LightingEvent::CellLevels { cells });
}

impl Simulation {
    /// Transfer the lighting transaction once, including fresh map creation.
    pub fn take_lighting_events(&mut self) -> Vec<LightingEvent> {
        self.lighting_sources.take_pending()
    }
}

pub(crate) fn retain_anim_cell_light(
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    anim: u64,
    cell: Option<(u16, u16)>,
) {
    lighting_sources.publish(LightingEvent::RetainAnimIntensity { anim, cell });
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn rebuild_lighting_sources_for_test(&mut self, rules: &RuleSet) {
        rebuild_lighting_sources_for_test(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.lighting_sources,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn rebuild_lighting_sources_for_test(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    rules: &RuleSet,
) {
    rebuild_lighting_sources_after_load(entities, interner, session, lighting_sources, rules);
}

/// VERA-only, as [`LightingSources`] records: the lights of the alive
/// (`+0x90`), unlimboed (`+0x81`), Marked (`+0x74`), undying buildings
/// with Health above 0 that have one by now: each that has opened
/// (`+0x6E4`, [`Self::light_building`] at Grand_Opening) and, in a
/// campaign, each other, which its Unlimbo lit (`0x00440D4D`). The
/// outgoing timeline restarts empty.
pub fn rebuild_lighting_sources_after_load(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    rules: &RuleSet,
) {
    *lighting_sources = LightingSources::default();
    let uses_local_shroud = session.uses_local_player_shroud();
    let ids: Vec<_> = entities
        .iter_with_core()
        .filter(|(_, entity, core)| {
            let status = core.status();
            status.is_object_alive()
                && !status.in_limbo()
                && status.cell_marked()
                && !status.is_dying()
                && core.is_alive()
                && (uses_local_shroud || entity.building_art.actually_placed())
        })
        .map(|(id, _, _)| id)
        .collect();
    for id in ids {
        light_building(entities, interner, lighting_sources, id, rules);
        // This eager compatibility projection must retain saved6EA.
        // Temporal660 alone does not disable614; DisableStuff does.
        if entities
            .get(id)
            .is_some_and(|entity| !entity.building_art.stuff_enabled())
        {
            lighting_sources.set_building_light_active(id, false);
        }
    }
    lighting_sources.pending.clear();
}

/// The light block BuildingClass::Unlimbo (`0x00440D6C..0x00440E02`) and
/// Grand_Opening's first opening (`0x004466D5..0x0044676C`) share: a type
/// with `LightIntensity=` (`+0xE34`) creates its LightSource at GetCoords
/// (vt+0x48 = `0x00447AC0`) when `+0x614` is null, then Enables it
/// (`0x00554A60`), which turns an existing, disabled light back on.
pub(crate) fn light_building(
    entities: &EntityStore,
    interner: &StringInterner,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    id: u64,
    rules: &RuleSet,
) {
    if lighting_sources.buildings.contains_key(&id) {
        lighting_sources.set_building_light_active(id, true);
        return;
    }
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.category() != crate::map::entities::EntityCategory::Structure {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let light = object.building_light();
    let Some(source) = point_light_from_object(
        crate::sim::movement::ground_pose::object_center_xy(entity),
        light.visibility_leptons(),
        light.intensity_units(),
        light.tint_units(),
    ) else {
        return;
    };
    lighting_sources.buildings.insert(id, source.clone());
    lighting_sources.pending.push(LightingEvent::Building {
        id,
        source: Some(source),
    });
}

impl Simulation {
    /// Logic55B4C6 and profile53C280->53AD00 must remain in order with source
    /// invalidations. A final-frame fingerprint cannot recover that history.
    pub fn publish_global_lighting(&mut self, palette: PaletteUpdate) {
        publish_global_lighting(
            &self.session,
            &mut self.lighting_sources,
            &self.lightning_storm,
            &self.psychic_dominator,
            palette,
        )
    }
}

/// Logic55B4C6 and profile53C280->53AD00 must remain in order with source
/// invalidations. A final-frame fingerprint cannot recover that history.
pub fn publish_global_lighting(
    session: &ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    palette: PaletteUpdate,
) {
    let cell_profile = lighting_cell_profile(session, lightning_storm, psychic_dominator);
    let constructor_rgb = palette_constructor_rgb(session, lightning_storm, psychic_dominator);
    lighting_sources.pending.push(LightingEvent::Global {
        state: *session.lighting(),
        cell_profile,
        palette,
        constructor_rgb,
    });
}

impl Simulation {
    /// Publish [`LightingEvent::RelightProfile`] after a change of
    /// [`Self::lighting_cell_profile`] or [`Self::palette_constructor_rgb`]
    /// that refreshes no cell. Presentation follows only this stream, so
    /// such a change publishes this itself.
    pub fn publish_relight_profile(&mut self) {
        publish_relight_profile(
            &self.session,
            &mut self.lighting_sources,
            &self.lightning_storm,
            &self.psychic_dominator,
        )
    }
}

/// Publish [`LightingEvent::RelightProfile`] after a change of
/// [`Self::lighting_cell_profile`] or [`Self::palette_constructor_rgb`]
/// that refreshes no cell. Presentation follows only this stream, so
/// such a change publishes this itself.
pub fn publish_relight_profile(
    session: &ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) {
    let cell_profile = lighting_cell_profile(session, lightning_storm, psychic_dominator);
    let constructor_rgb = palette_constructor_rgb(session, lightning_storm, psychic_dominator);
    lighting_sources
        .pending
        .push(LightingEvent::RelightProfile {
            cell_profile,
            constructor_rgb,
        });
}

impl Simulation {
    /// LightConvert555DA0's constructor branches555E50..556067: Storm first,
    /// then fading-in Nuke/Chrono, then active Dominator. This differs from
    /// both UpdateLighting's selection and a Cell's Ground/Level reader.
    pub fn palette_constructor_rgb(&self) -> Option<[i32; 3]> {
        palette_constructor_rgb(
            &self.session,
            &self.lightning_storm,
            &self.psychic_dominator,
        )
    }
}

/// LightConvert555DA0's constructor branches555E50..556067: Storm first,
/// then fading-in Nuke/Chrono, then active Dominator. This differs from
/// both UpdateLighting's selection and a Cell's Ground/Level reader.
pub fn palette_constructor_rgb(
    session: &ScenarioSession,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) -> Option<[i32; 3]> {
    let profile = if crate::sim::superweapon::lightning_storm::raging(lightning_storm) {
        ScenarioLightingProfile::Ion
    } else if session.lighting().nuke_flash_fading_in() || session.chrono_screen().active() {
        ScenarioLightingProfile::Nuke
    } else if crate::sim::superweapon::psychic_dominator::active(psychic_dominator) {
        ScenarioLightingProfile::Dominator
    } else {
        return None;
    };
    Some(session.lighting().profile(profile).alternate_rgb())
}

impl Simulation {
    /// The profile whose Ground/Level a cell's refresh reads
    /// (`CellClass::RefreshRetainedLightingScalars @ 0x00484680`,
    /// `ProcessColourComponents` at `0x004844C4`): the Ion one while a storm
    /// rages (`LightningStorm::IsActive @ 0x0053A100`), else the Dominator's
    /// while one is active (`PsyDom::Active @ 0x0053B400`, its fade back
    /// included; a full relight's top scalar then reads NukeLevel,
    /// [`ScenarioLightingState::relight_top_level`]), else the nuke's while
    /// its flash fades in (`NukeFlash::IsFadingIn @ 0x0053A110`, `0x0048450F`),
    /// else the ordinary one.
    pub fn lighting_cell_profile(&self) -> ScenarioLightingProfile {
        lighting_cell_profile(
            &self.session,
            &self.lightning_storm,
            &self.psychic_dominator,
        )
    }
}

/// The profile whose Ground/Level a cell's refresh reads
/// (`CellClass::RefreshRetainedLightingScalars @ 0x00484680`,
/// `ProcessColourComponents` at `0x004844C4`): the Ion one while a storm
/// rages (`LightningStorm::IsActive @ 0x0053A100`), else the Dominator's
/// while one is active (`PsyDom::Active @ 0x0053B400`, its fade back
/// included; a full relight's top scalar then reads NukeLevel,
/// [`ScenarioLightingState::relight_top_level`]), else the nuke's while
/// its flash fades in (`NukeFlash::IsFadingIn @ 0x0053A110`, `0x0048450F`),
/// else the ordinary one.
pub fn lighting_cell_profile(
    session: &ScenarioSession,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) -> ScenarioLightingProfile {
    if crate::sim::superweapon::lightning_storm::raging(lightning_storm) {
        ScenarioLightingProfile::Ion
    } else if crate::sim::superweapon::psychic_dominator::active(psychic_dominator) {
        ScenarioLightingProfile::Dominator
    } else if session.lighting().nuke_flash_fading_in() {
        ScenarioLightingProfile::Nuke
    } else {
        ScenarioLightingProfile::Normal
    }
}

/// `ScenarioClass::UpdateLighting @ 0x0053C280`: the ambient target
/// (`+0x3530`) and RecalcLighting's tint come from the nuke's profile
/// while its flash fades in (`0x00A9FABC == 1`), else the Ion profile
/// while a storm rages (`0x00A9FAB4`), else the Dominator's while its
/// status is neither 0 nor 5 (`0x0053C313..0x0053C31F`), else the
/// ordinary one (`RecalcLighting(-1, -1, -1, 0)`). Active chrono screen
/// (`53BAD0`, set by127/53B460) shares the first nuke arm. Original
/// controls: superweapon_oracle.json/update_lighting, chrono=1.
pub(crate) fn update_lighting(
    session: &mut ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) {
    let profile = if session.lighting().nuke_flash_fading_in() || session.chrono_screen().active() {
        ScenarioLightingProfile::Nuke
    } else if crate::sim::superweapon::lightning_storm::raging(lightning_storm) {
        ScenarioLightingProfile::Ion
    } else if crate::sim::superweapon::psychic_dominator::tints_scenario(psychic_dominator) {
        ScenarioLightingProfile::Dominator
    } else {
        ScenarioLightingProfile::Normal
    };
    // Ares hook 53C280 (10037B50): the raging storm's type
    // (CurrentLightningStorm) and the active Dominator's (CurrentPsyDom)
    // answer their Light.*; CurrentNukeType is kept only for the flash's
    // own ChangeLighting.
    // No Ares storm or Dominator is current in a game without Ares, so
    // there the stock profile is selected alone.
    let light = match profile {
        ScenarioLightingProfile::Ion => lightning_storm.ares_light(),
        ScenarioLightingProfile::Dominator => psychic_dominator.ares_light(),
        _ => None,
    };
    session.lighting_mut().select_ares(profile, light);
    publish_global_lighting(
        &*session,
        lighting_sources,
        lightning_storm,
        psychic_dominator,
        PaletteUpdate::from_scenario(&session.lighting()),
    );
}

/// User-load685120 ->53AB50 reselects from the incoming effect globals.
/// The detached client lighting installation consumes this one refresh.
pub(crate) fn reinitialize_lighting_after_user_load(
    session: &mut ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) {
    debug_assert!(lighting_sources.pending().is_empty());
    update_lighting(
        session,
        lighting_sources,
        lightning_storm,
        psychic_dominator,
    );
    lighting_sources.discard_pending();
}
