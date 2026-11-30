//! TAction42's direct detonation uses the existing coordinate, animation,
//! flash and synchronous area-damage owners. It does not construct a Bullet.

use super::{FrameEffects, Simulation};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::combat::{CombatLightRequest, RAD_NO_ATTACKER, detonation_anim, world_receiver};
use crate::sim::intern::InternedId;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::trigger_camera::trigger_cell_coord;

impl Simulation {
    /// Original DoExplosionAt6E2390..6E251B, reached by Execute42 at6DECDD.
    /// `weapon_index` is an ordinal in the live WeaponType array88756C;
    /// neither the incoming Trigger House nor an attacker's modifiers apply.
    /// The array's order, Damage and Warhead are native goldens
    /// (tools/spatial_oracle/trigger_do_explosion.{json,meta.json}); the
    /// body's call order and arguments rest on instruction reading.
    ///
    /// The result carries the shared area owner's bridge-change receipt to
    /// the dispatcher. Unavailable safe Rust inputs return None; original
    /// unchecked array/null accesses are outside the comparison coverage.
    pub(crate) fn trigger_explosion_at_waypoint(
        &mut self,
        rules: &RuleSet,
        weapon_index: i32,
        waypoint: i32,
        overlays: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<bool> {
        let cell = self.session.waypoint_cell(waypoint)?;
        let weapon = rules.weapon_by_array_index(weapon_index)?;
        self.trigger_explosion_at_cell(
            rules,
            weapon,
            cell,
            (RAD_NO_ATTACKER, None),
            overlays,
            frame_effects,
        )
    }

    /// [`Self::trigger_explosion_at_waypoint`] after the waypoint's cell and
    /// the weapon are resolved. A Wasm module's `DetonateWeapon` passes its
    /// cell and an optional `source` (object, house) for kill credit, which
    /// the trigger action never has.
    pub(crate) fn trigger_explosion_at_cell(
        &mut self,
        rules: &RuleSet,
        weapon: &WeaponType,
        cell: (i16, i16),
        source: (u64, Option<InternedId>),
        overlays: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<bool> {
        // 6E23A8..6E2426: signed centre, ground, then separate raw bridge
        // flag queries. Share their existing owner, including Dummy writes.
        let [x, y, z] = trigger_cell_coord(self.resolved_terrain.as_ref(), cell)?;
        let coordinate = ProjectileCoord::new(x, y, z);
        let damage = weapon.damage;
        // A null Warhead makes SelectAnim (48A4FF), Flash (48A652) and
        // AreaDamage (4892D7) each return early; 6E2513 still succeeds.
        let Some(warhead) = rules.weapon_warhead(weapon) else {
            return Some(false);
        };

        // 6E244F..6E24B8: raw cell land feeds SelectAnim48A4F0. Construct
        // immediately (2600h/-15), so Anim.Start precedes the outer damage.
        let land = detonation_anim::land_at(
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            coordinate,
        );
        if let Some(effect) = detonation_anim::explosion_effect(
            &mut self.interner,
            &mut self.scenario_rng,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            &self.lightning_storm,
            rules,
            warhead,
            damage,
            land,
            coordinate,
            coordinate,
            false,
        ) {
            super::damage_consequences::admit_explosion_effect(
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
                &mut self.houses,
                &self.effect_anims,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                effect,
            );
        }

        // 6E24BD..6E250B: Flash48A620, then AreaDamage489280. Rules remain
        // immutable during a VERA action; both consume the same selected WH.
        let warhead_ref = self.interner.intern(&warhead.id);
        self.combat_light_requests.emit(CombatLightRequest::Impact {
            target_id: None,
            damage,
            warhead_ref,
            coord: coordinate,
            force_create: false,
            flags: 0,
        });
        let (attacker, attacker_house) = source;
        Some(
            world_receiver::apply_area_damage(
                self,
                rules,
                overlays,
                coordinate,
                damage,
                warhead,
                true,
                (attacker, attacker_house, warhead_ref),
                frame_effects,
            )
            .bridge_state_changed,
        )
    }
}
