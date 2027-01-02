//! Debris/weather pools, ART smudge/projectile metadata, audio, and weapon FLH.

use std::collections::BTreeMap;
use std::hash::Hash;

use crate::rules::object_type::ObjectCategory;
use crate::util::state_hasher::StateHasher;

use super::super::RuleSet;

impl RuleSet {
    pub(super) fn hash_art_audio_and_weapon_config(&self, hasher: &mut StateHasher) {
        // Selection order and duplicate references affect the scenario RNG's
        // consumers, including the truncated retail pool's unread AnimType D.
        self.general.metallic_debris.hash(hasher);
        self.general.weather_con_clouds.hash(hasher);
        self.general.weather_con_bolts.hash(hasher);
        self.bridge_rules.explosions.hash(hasher);
        self.animation_sequences.hash(hasher);
        self.unit_shp_read_states.hash(hasher);
        self.effect_assets.hash(hasher);
        self.voxel_assets.hash(hasher);
        self.voxel_model_plan.hash(hasher);
        self.buildup_assets.hash(hasher);
        self.rubble_assets.hash(hasher);
        self.terrain_assets.hash(hasher);
        self.alpha_images.hash_declared_pictures(hasher);
        b"art-smudge-config-v2".hash(hasher);
        self.art_registry.fold_smudge_anim_dims(hasher);
        // These effective Bullet values feed FireAt and drawing after load. Hash
        // consumed values in canonical type order, not ART insertion order,
        // authored-key presence, or unrelated presentation metadata.
        b"art-projectile-config-v4".hash(hasher);
        Self::by_upper_id(self.projectile_entries().map(|(id, p)| {
            (
                id,
                (
                    (
                        &p.image,
                        &p.image_loads,
                        p.voxel_image_load(),
                        p.voxel,
                        p.theater,
                        p.new_theater,
                        p.inviso,
                    ),
                    (p.rotates, p.flat, p.anim_palette, p.color_scheme()),
                    (
                        p.use_line_trail,
                        p.line_trail_color,
                        p.line_trail_color_decrement,
                    ),
                    (
                        p.anim_low,
                        p.anim_high,
                        p.anim_rate,
                        p.spawn_delay,
                        &p.trailer,
                    ),
                ),
            )
        }))
        .hash(hasher);
        // The fixed SOUNDMD registry changes which names resolve even when
        // Rules text is identical. Empty versus nonempty vectors gates Main
        // draws; list order/duplicates select the sound. Hash effective lists
        // in canonical type order, independently of registry insertion order.
        b"resolved-type-sound-lists-v4".hash(hasher);
        if self.ares {
            let promotion_sounds = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let sounds = (
                        object.promotion_sound_override(false),
                        object.promotion_sound_override(true),
                    );
                    (sounds.0.is_some() || sounds.1.is_some())
                        .then(|| ((object.category, object.id.to_ascii_uppercase()), sounds))
                })
                .collect::<BTreeMap<_, _>>();
            if !promotion_sounds.is_empty() {
                b"ares-type-promotion-sounds-v1".hash(hasher);
                promotion_sounds.hash(hasher);
            }
        }
        self.general.voice_ifv_repair().hash(hasher);
        self.general.upgrade_veteran_sound.hash(hasher);
        self.general.upgrade_elite_sound.hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (
                        &object.voice_select,
                        &object.voice_select_enslaved,
                        object.voice_move(),
                        object.voice_enter(),
                        object.voice_capture(),
                        object.voice_harvest(),
                        &object.move_sound,
                        &object.voice_special_attack,
                        &object.voice_feedback,
                        object.voice_attack(),
                        std::array::from_fn::<_, 4, _>(|slot| {
                            object.voice_attack_override((slot / 2) as i32, slot % 2 != 0)
                        }),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| {
                (
                    object.id.to_ascii_uppercase(),
                    self.building_launch_height(object),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        // Elite Airstrike fallbacks depend on reached pass boundaries, not
        // merely merged text; managers copy these values into gameplay state.
        b"airstrike-settings-v1".hash(hasher);
        self.general.airstrike_abort_sound.hash(hasher);
        self.general.airstrike_attack_voice.hash(hasher);
        self.general.laser_target_color.hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    &object.airstrike,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        // Radial launch settings likewise survive earlier reached passes even
        // when the current source stack omits their key.
        b"radial-fire-segments-v1".hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    object.radial_fire_segments,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        // Reached-pass barrel resets are not derivable from final merged text.
        b"voxel-recoil-config-v1".hash(hasher);
        for object in &self.object_list {
            object.recoil.hash(hasher);
        }
        // The same current source stack can retain different FV mappings from
        // earlier Process calls. Gunner initialization and passenger entry use
        // these fields, so restore must compare the effective owner state.
        b"gunner-turret-config-v1".hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (
                        object.gunner,
                        object.ifv_mode,
                        object.turret_count,
                        &object.gunner_turrets,
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        // GetFLH consumes the retained type records and the existing pivot.
        b"art-weapon-flh-v2".hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                let art = self
                    .art_registry
                    .get(&object.image)
                    .or_else(|| self.art_registry.get(&object.id));
                let slots = (0..object.weapon_record_count())
                    .map(|index| {
                        let elite = object
                            .elite_weapon_list
                            .get(index)
                            .is_some_and(Option::is_some);
                        (
                            object.weapon_flh(index as i32, false),
                            object.weapon_flh(index as i32, elite),
                        )
                    })
                    .collect::<Vec<_>>();
                let ports = object.open_topped.then(|| {
                    (0..5)
                        .map(|port| object.alternate_fire_flh(port, self.phobos))
                        .collect::<Vec<_>>()
                });
                let turret_offset =
                    art.map_or([0; 3], |art| art.effective_turret_offset(self.phobos()));
                let consumed = (turret_offset, slots, ports);
                (object.id.to_ascii_uppercase(), consumed)
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        if self.kratos() {
            let extra_fire_art_flh = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let art = self
                        .art_registry
                        .get(&object.image)
                        .or_else(|| self.art_registry.get(&object.id))?;
                    let pair = &art.kratos_extra_fire_flh;
                    (pair.base.enabled || pair.elite.enabled)
                        .then(|| (object.id.to_ascii_uppercase(), pair.clone()))
                })
                .collect::<BTreeMap<_, _>>();
            if !extra_fire_art_flh.is_empty() {
                b"kratos-art-extra-fire-flh-v1".hash(hasher);
                extra_fire_art_flh.hash(hasher);
            }
        }
    }
}
