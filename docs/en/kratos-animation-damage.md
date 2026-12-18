---
layout: default
title: "Animation damage takeover"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Animation damage takeover

`[CombatDamage] AllowAnimDamageTakeOverByKratos=` (default `yes`) makes Kratos' animation damage
replace the stock/Ares animation damage path. `AllowDamageIfDebrisHitWater=` (default `yes`)
lets a bouncing debris animation deal its Kratos damage when it lands in water. With Phobos
active, Phobos' `0x423CC7` water hook skips the `0x423CD5` hook, so this water damage does not
act in a Kratos+Phobos game.

```ini
[CombatDamage]
AllowAnimDamageTakeOverByKratos=yes
AllowDamageIfDebrisHitWater=yes

[KRATOS_ANIM]
Damage=20
Damage.Delay=4
Damage.InitDelay=1
Damage.KillByCreater=yes
Warhead=HE
Warhead.PlayAnim=yes
Weapon=KRATOS_GUN
Weapon.AllowDamage=yes
```

On an `[AnimType]` section:

- `Damage=` is the animation's damage. `Damage.InitDelay=` is the delay before the first pulse
  (defaults to `Damage.Delay`; set `0` for the first frame) and `Damage.Delay=` is the wait after
  each pulse (default `0`). `Damage.Delay=` and `Weapon=` are shared with Ares' AnimType reader,
  so they do not turn Kratos on by themselves; set `[General] Kratos=yes` (or another Kratos
  key) when a Kratos game uses only those two.
- `Damage.KillByCreater=yes` makes the pre-update check whether the animation's owning/attached
  Techno is dead, reproducing Kratos' `OnUpdate_Damage`: that check's local `pCreater` shadows
  the stored creator, so an owner-only animation (one no `SetAnimCreater` path gave a creator,
  unlike bullet animations) still damages with no attacker. A creator installed explicitly, as
  the bullet hooks do, receives credit for kills and the owner house is carried with the damage;
  a dead creator is cleared and later damage has no attacker. With `no` (the default) the dead
  latch starts set and no creator is attributed.
- The warhead arm uses `Warhead=` (an existing warhead section) for area damage; `Warhead.PlayAnim=yes`
  also plays the warhead's damage animation at the impact cell through the default `AnimClass`
  constructor (`drawFlags 0x600`, `ZAdjust 0`, no owner).
- A present `Weapon=` selects the weapon arm instead of the warhead arm. `Weapon.AllowDamage=yes`
  takes the weapon's damage instead of `Damage=`. The weapon must already exist in the rules
  registry (declared in `WeaponTypes` when Ares rules are read, or referenced by a TechnoType
  weapon slot); an unresolved weapon or one without a warhead logs a warning and deals nothing.
  A weapon without a projectile also logs a warning, but still restarts `Damage.Delay`.
- Bullet warhead animations and death debris inherit the bullet's source house and creator, so
  Kratos damage from them keeps its attacker.

The frame hook is `0x424513` (`AnimClass::AI` damage, resume `0x42464C`), the pre-update hook is
`0x423AC0`, and the bounce landing hooks are `0x423CD5` (water) and `0x423E7B` (dry land). The
implementation lives in `src/sim/anim_class/kratos_damage.rs`; the per-animation timer and
creator latch are persistent save fields with a hash marker only when set.

RESIDUAL: when Phobos is active, its `0x423CC7` hook skips the Kratos `0x423CD5`
water hook, so the Kratos custom water wake/splash selection does not run there
and VERA falls back to the stock water presentation (see
[Debris water behavior, animation damage and VXL debris](kratos-debris-water-and-vxl.md)).
Kratos also skips Phobos' multi-effect bullet warhead animation path and
creates one animation; VERA does the same while Kratos is on. The pre-update
timer/creator latch runs once the animation's type is a damage candidate, so an
animation switched by `Next=` from a non-candidate type into a candidate type
starts that state on the new type's first update rather than from construction.
