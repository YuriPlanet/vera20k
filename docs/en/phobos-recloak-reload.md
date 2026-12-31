---
layout: default
title: "Optional Phobos cloaking while rearming and in range"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos cloaking while rearming and in range

Every VERA20K build contains this Phobos feature. The game's Phobos switch
turns it on; with the switch off, stock gamemd behavior stays.

With the switch on, a weapon with `DecloakToFire=no` no longer keeps its firer
visible in two places: while the weapon reloads, and while its current target
is in range. Submarines, Dolphins and Giant Squids can therefore dive again
while they attack, and the Boomer does so with its torpedoes. A shell already
in flight still counts for a firer that cloaks meanwhile. The keys are the
stock weapon `DecloakToFire` values (default `yes`); Phobos adds no INI key.

## Native sites

- `TechnoClass::GetROF @ 0x006FCFA0`: Phobos
  `TechnoClass_RearmDelay_CanCloakDuringRearm` (`0x006FCFE0`) records
  `TechnoExt::CanCloakDuringRearm = !pWeapon->DecloakToFire` for the weapon
  whose rearm timer is starting. `TechnoClass_IsReadyToCloak_Wrapper`
  temporarily stops that timer while `CanCloakDuringRearm` is set, so the
  reload gate lets the object cloak.
- `TechnoClass::InWeaponRange` (`0x006F7792`): Phobos
  `TechnoClass_InWeaponRange_DecloakToFire` answers false when a ready object's
  selected weapon has `DecloakToFire=no`, leaving the range gate open for the
  cloak.
- `BulletClass::PointerExpired @ 0x004684E0`: Phobos
  `BulletClass_PointerExpired_OwnerFix` (`0x00468503`) keeps a projectile's
  owner unless the expired object is being removed (`UnInit`), so a shell in
  flight still counts for a firer that cloaks meanwhile.

Source: `src/Ext/Techno/Hooks.Cloak.cpp`, `src/Ext/Techno/Hooks.Firing.cpp` and
`src/Misc/Hooks.BugFixes.cpp`, by the Phobos Developers.

## Where VERA20K owns it

- `sim/world/techno_ai_cloak.rs`: `stock_cloak_tick_facts` reads the saved
  rearm flag and selects the range-gate weapon against the current target at
  the live Gattling stage.
- `sim/game_entity/gunner.rs`: `rearm_after_fire` stores the fired weapon's
  `!DecloakToFire` in `Seldom::can_cloak_during_rearm`; the field is saved and
  older saves migrate to false.
- `sim/combat/world_fire/shot_phases.rs`: `rearm_firer` passes the Phobos
  switch and the fired weapon's flag.
- `sim/projectile.rs` and `sim/world/lifecycle/pointer_expiry.rs`:
  `ProjectileStore::pointer_expired` takes `keep_source`, keeping the owner on
  `Detach_All` while Phobos plays and clearing it on `UnInit`.