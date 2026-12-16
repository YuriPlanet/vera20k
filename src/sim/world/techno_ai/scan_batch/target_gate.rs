// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The scanner owns target selection and the validity of its choice. The
//! worker checks ordinary pairs once, without borrowing an order or RNG.
//! The caller still checks releases, allegiance, position and both write
//! stamps before accepting the result. Live retries share the same query.

use super::{
    ActiveWaveLinks, EntityCategory, EntityStore, FireError, FogState, GameEntity, HouseAlliances,
    Houses, OccupancyGrid, OverlayGrid, PowerStates, ResolvedTerrainGrid, RuleSet, ScenarioSession,
    StringInterner, TargetKind, TerrainObjectStore, VoxelAnimStore, select_weapon,
};
use crate::sim::combat::parallel_fire::PairReads;
use crate::sim::world::techno_ai::target_scan::fire_subject;

pub(super) struct TargetGate<'a> {
    pub(super) occupancy: &'a OccupancyGrid,
    pub(super) entities: &'a EntityStore,
    pub(super) spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    pub(super) bombs: &'a crate::sim::bomb::BombList,
    pub(super) voxel_anims: &'a VoxelAnimStore,
    pub(super) interner: &'a StringInterner,
    pub(super) terrain_objects: &'a TerrainObjectStore,
    pub(super) session: &'a ScenarioSession,
    pub(super) fog: &'a FogState,
    pub(super) alliances: &'a HouseAlliances,
    pub(super) active_wave_links: &'a ActiveWaveLinks,
    pub(super) houses: &'a Houses,
    pub(super) terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) overlays: Option<&'a OverlayGrid>,
    pub(super) power_states: &'a PowerStates,
    pub(super) rules: &'a RuleSet,
}

impl TargetGate<'_> {
    pub(super) fn independent(
        spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
        entity: &GameEntity,
    ) -> bool {
        entity.passenger_role().transporter().is_none()
            && entity.passenger_role().inside_transport().is_none()
            && entity.passenger_role().passenger_count() == 0
            && entity.passenger_role().occupants().count() == 0
            && spawn_managers.get(entity.stable_id()).is_none()
            && entity.seldom.tether.partner().is_none()
    }

    /// Worker mode declines any check that needs additional mutable
    /// participants. An absent live subject always rejects the choice.
    pub(super) fn accepts(
        &self,
        scanner: &GameEntity,
        pick: u64,
        check_range: bool,
        prepared: Option<(&super::ObjectType, &super::FirerPart)>,
    ) -> Option<bool> {
        let Self {
            occupancy,
            entities,
            spawn_managers,
            bombs,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            fog,
            alliances,
            active_wave_links,
            houses,
            terrain,
            overlays,
            power_states,
            rules,
        } = *self;
        let id = scanner.stable_id();
        let worker = prepared.is_some();
        if worker
            && (rules.ares()
                || rules.ares_form()
                || rules.phobos()
                || rules.kratos()
                || !matches!(
                    scanner.category(),
                    EntityCategory::Unit | EntityCategory::Infantry
                )
                || !matches!(
                    entities.get(pick)?.category(),
                    EntityCategory::Unit | EntityCategory::Infantry
                ))
        {
            return None;
        }
        let target = TargetKind::Entity(pick);
        let weapon = select_weapon(
            entities,
            interner,
            terrain_objects,
            alliances,
            terrain,
            overlays,
            session.binary_frame(),
            rules,
            id,
            Some(target),
        );
        if worker
            && !(PairReads {
                entities,
                spawn_managers,
                interner,
                rules,
                session,
            })
            .covers(scanner, entities.on_bridge(id), target, weapon)
        {
            return None;
        }
        let Some(subject) = fire_subject(
            occupancy,
            entities,
            spawn_managers,
            bombs,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            fog,
            alliances,
            active_wave_links,
            houses,
            terrain,
            overlays,
            power_states,
            rules,
            id,
            Some(target),
            weapon,
        ) else {
            return (!worker).then_some(false);
        };
        // A temporary refusal can precede the range test. Reuse this
        // subject for the explicit range query in that case.
        let result = match prepared {
            Some((obj, fire)) if std::ptr::eq(obj, subject.obj) => {
                subject.fire_error_with(fire, check_range)
            }
            Some(_) => return None,
            None => subject.fire_error(check_range),
        };
        Some(match result {
            FireError::Illegal | FireError::Cant => false,
            FireError::Range => !check_range,
            FireError::Rearm | FireError::Ammo | FireError::Cloaked | FireError::Busy => {
                !check_range || subject.in_range()
            }
            _ => true,
        })
    }
}
