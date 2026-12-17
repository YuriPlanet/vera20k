//! Combat and damage functions that take the whole simulation, by file.
//!
//! A function that takes the world can read and write everything in it, so
//! its signature says nothing of what a shot or a hit touches. One that takes
//! the owners it uses does, and can run beside others that use different
//! ones. The count in each file here is pinned exactly and only goes down.
//!
//! What takes the world is what [`world_fns`] finds: `&self` or `&mut self`
//! of `Simulation`, a `Simulation` parameter, or a method of a struct that
//! holds a world borrow. A struct, trait object or closure that carries the
//! world for a function in its place is no way round the count.

use super::client_owners::{assert_sorted, exact_pin_changes};
use super::{source_files, src_root, world_fns};
use std::collections::BTreeMap;

/// Combat, and the code outside its directory that carries out what shots,
/// bullets and damage do: path prefixes from `src/`.
const COMBAT: &[&str] = &[
    "sim/anim_class/damage_fire",
    "sim/anim_class/kratos_damage",
    "sim/attach_effect/combat",
    "sim/combat/",
    "sim/ext_modules/projectiles",
    "sim/ext_state/projectiles",
    "sim/projectile",
    "sim/world/bridge_damage_dispatch",
    "sim/world/combat_phase",
    "sim/world/damage_consequences",
    "sim/world/sim_combat_commit",
    "sim/world/trigger_explosion",
];

#[test]
fn combat_functions_that_take_the_world_are_pinned_per_file() {
    let files = source_files(src_root());
    let unused: Vec<&str> = COMBAT
        .iter()
        .copied()
        .filter(|prefix| !files.iter().any(|file| file.rel.starts_with(prefix)))
        .collect();
    assert!(
        unused.is_empty(),
        "COMBAT prefixes that match no file: {unused:?}\n\
         Follow the code to its new path, so its count stays pinned."
    );
    let fns = world_fns(files);
    let mut found: BTreeMap<&str, (&str, Vec<(&str, usize)>)> = BTreeMap::new();
    for f in &fns {
        let (rel, name) = f.key.split_once(':').expect("a `file:function` key");
        if !COMBAT.iter().any(|prefix| rel.starts_with(prefix)) {
            continue;
        }
        let takers = found.entry(rel).or_insert_with(|| {
            let code = files
                .iter()
                .find(|file| file.rel == rel)
                .and_then(|file| file.production.as_deref());
            (code.expect("a scanned production file"), Vec::new())
        });
        takers.1.push((name, f.at));
    }
    assert_sorted(
        COMBAT_WORLD_TAKERS.iter().map(|&(file, _)| file),
        "COMBAT_WORLD_TAKERS",
    );
    let (changes, lines) =
        exact_pin_changes(&found, COMBAT_WORLD_TAKERS, |file| format!("\"{file}\""));
    assert!(
        changes.is_empty(),
        "combat functions that take the whole simulation, by file \
         (pinned -> found [name:line]):\n{}\n\
         More: a new function takes the world. Take the owners it uses instead, or \
         return what must happen as data for a caller that holds the world to apply.\n\
         Fewer: lower the pin, so the count stays down.\n\
         Lines for COMBAT_WORLD_TAKERS (sorted by file):\n{}",
        changes.join("\n"),
        lines.join("\n")
    );
}

/// Each combat file's count of functions that take the world.
#[rustfmt::skip]
const COMBAT_WORLD_TAKERS: &[(&str, usize)] = &[
    ("sim/anim_class/damage_fire.rs", 1),
    ("sim/anim_class/kratos_damage.rs", 2),
    ("sim/attach_effect/combat.rs", 5),
    ("sim/combat/aircraft_release.rs", 2),
    ("sim/combat/ares_warhead_effects.rs", 1),
    ("sim/combat/base_defense_response.rs", 1),
    ("sim/combat/crit.rs", 3),
    ("sim/combat/destruction_effects.rs", 3),
    ("sim/combat/fire_plan.rs", 1),
    ("sim/combat/laser.rs", 1),
    ("sim/combat/object_health.rs", 1),
    ("sim/combat/parasite.rs", 8),
    ("sim/combat/parasite_grapple.rs", 2),
    ("sim/combat/phobos_airburst.rs", 2),
    ("sim/combat/projectile_delivery.rs", 3),
    ("sim/combat/railgun.rs", 1),
    ("sim/combat/receiver_death.rs", 2),
    ("sim/combat/receiver_health.rs", 1),
    ("sim/combat/receiver_radiation.rs", 3),
    ("sim/combat/record_kill.rs", 3),
    ("sim/combat/shrapnel.rs", 1),
    ("sim/combat/veterancy.rs", 2),
    ("sim/combat/web_burst.rs", 1),
    ("sim/combat/world_fire.rs", 7),
    ("sim/combat/world_receiver.rs", 16),
    ("sim/combat/world_receiver/area_damage.rs", 1),
    ("sim/ext_modules/projectiles.rs", 1),
    ("sim/ext_state/projectiles.rs", 1),
    ("sim/world/bridge_damage_dispatch.rs", 5),
    ("sim/world/combat_phase.rs", 1),
    ("sim/world/damage_consequences.rs", 1),
    ("sim/world/sim_combat_commit.rs", 11),
    ("sim/world/trigger_explosion.rs", 2),
];
