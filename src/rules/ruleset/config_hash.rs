//! `RuleSet::simulation_config_hash`: the compatibility identity of the
//! loaded rules and the ART inputs bound to them.

use super::RuleSet;

mod ares_and_process_state;
mod ares_projectiles_and_particles;
mod art_audio_and_weapons;
mod building_art;
mod core_and_retained;
mod extensions_combat_and_placement;
mod extensions_early;
mod file_inputs;
mod later_parts;
mod phobos_warheads_and_ai;

impl RuleSet {
    /// Compatibility identity for processed rules plus the resolved animation,
    /// effect-frame, terrain-spawner frame, smudge-selection, projectile
    /// launch and TechnoType `CanBeHidden=` and `Palette=` ART inputs bound to
    /// this ruleset.
    /// Other asset-derived simulation inputs are added by later ownership
    /// slices and are not claimed by this hash yet. Replays and saves compare
    /// it across platforms, so it folds with the portable
    /// [`StateHasher`](crate::util::state_hasher::StateHasher).
    ///
    /// A new part is one entry at the end of `later_parts::LATER_PARTS`, not
    /// a new fold here.
    pub fn simulation_config_hash(&self) -> u64 {
        self.digest_with(later_parts::LATER_PARTS)
    }

    /// The digest's inline parts, in the exact byte-stream order they fold.
    /// Moving or reordering any section below changes every existing digest.
    fn config_hash_parts(&self) -> crate::util::state_hasher::StateHasher {
        let mut hasher = crate::util::state_hasher::StateHasher::new();
        self.hash_core_and_retained_rules(&mut hasher);
        self.hash_early_extension_rules(&mut hasher);
        self.hash_combat_and_placement_extensions(&mut hasher);
        self.hash_ares_and_process_retained_state(&mut hasher);
        self.hash_ares_projectiles_and_particles(&mut hasher);
        self.hash_phobos_warheads_and_ai_rules(&mut hasher);
        self.hash_art_audio_and_weapon_config(&mut hasher);
        self.hash_building_body_config(&mut hasher);
        self.hash_building_slot_config(&mut hasher);
        hasher
    }
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "config_hash_tests.rs"]
mod tests;
