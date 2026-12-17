# Kratos compatibility

VERA20K is starting a Rust-native port of [Kratos PP](https://github.com/ChrisLv-CN/KratosPP),
the C++ extension for Yuri's Revenge. Like Ares it is in every build, the release build too,
and the default Auto setting enables it when a game's data calls for it.

## The Kratos switch

Kratos plays in a game whose rules, art, mode or map hold a key that only a Kratos reader reads
(`src/rules/kratos_switch.rs`). The prone firing reader uses the final infantry Image after rules, mode and map overrides. Its ART reads
travel with the processed rules; the dedicated AnimType ART keys (`Damage.InitDelay`,
`Damage.KillByCreater`, `Warhead.PlayAnim`, `Weapon.AllowDamage`, `WakeAnimOnWater`,
`ExpireAnimOnWater`) are read when the ART registry
is installed, after the Rules projection, and can still turn Auto on unless `[General] Kratos=`
or the launch setting decides. Startup rules also scan the fixed ART snapshot for these keys, so
the multiplayer rules digest and rules parts carry that answer before a match installs the
registry. The answer is stored with the Rules, so a save, a replay and
every player in an online match reach it again from the same files. The log names the deciding
key, e.g.
`Kratos plays in this game: [GI] PrimaryCrawlingFLH is a Kratos key`, so a modder can see why.

A key that a stock, Ares or Phobos reader also reads in that section does not turn Kratos on:
Kratos readers parse with those readers, as Phobos' do, and a key two extensions read turns
neither on. Retail data holds no Kratos key, so a retail game plays as the original.

`RuleSet::kratos()` is the one answer sim and presentation read. A Kratos key that no ported
piece reads yet does not turn the switch on, so adding a key alone never changes a game.

## The Kratos setting

Kratos PP has no master switch: installing `Kratos.dll` plays it, its default values included.
VERA has no DLL, so the switch follows NPatch's three layers: the game's data master switch
`[General] Kratos=`, the launch setting below, and the automatic key detection above.

```ini
[General]
Kratos=yes
```

`[General] Kratos=` is the data master switch. `yes` plays Kratos with its default values even
when no Kratos key is present; `no` keeps them off even when one is; absent leaves the answer
to the keys. The key is a plain read, so its own presence never turns Kratos on, and the log
names it when it decides.

The Options screen's Extensions page carries the launch setting,
`[VERA] Kratos=Auto|On|Off` in VERA.INI:

- **Auto**, the default, lets the game's data decide (the keys above).
- **On** plays Kratos in every game, so a mod that only relies on Kratos' default values, such
  as the prone `Z=20`, gets them without writing a key.
- **Off** plays none: a Kratos key turns nothing on, so a Kratos mod reads as the original game.

A mod can also declare `[Extensions] Kratos=yes` in its `mod.ini`. That makes this launch play
Kratos, as if it shipped the extension; with the player's setting Off VERA refuses the mod and
says how to turn Kratos back on. The setting is read at start, like the Ares one, and the rules
a game loads carry it, so a save, a replay and every peer reach the same answer.

## Prone firing offset

Kratos PP v0.2.4 changes the muzzle of infantry whose final rules leave `Fearless=no`.
Use these three keys in the ART section named by the infantry type's final `Image=`.
Each can enable Auto.

```ini
[GI]
PrimaryCrawlingFLH=20,0,20
ElitePrimaryCrawlingFLH=30,0,20
SecondaryCrawlingFLH=0,0,20
```

The three numbers are forward, lateral and vertical offsets in leptons. While standing,
the infantry uses its named primary or secondary fire coordinate. While prone, an
omitted coordinate defaults to the matching standing offset with height 20. Elite rank
selects the elite offsets even when the unit still uses its ordinary gun.

For the elite secondary weapon, v0.2.4 reads `EliteSecondaryFireFLH` for both stances.
Giving that key an explicit height also sets the prone height. If omitted, the prone
offset uses `SecondaryFireFLH` with height 20. The similarly named
`EliteSecondaryCrawlingFLH` has no effect in this release. Only weapon slots 0 and 1
use these rules. [Upstream ART reader](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLHData.h#L19-L39)

VERA resolves the offset for each shooter when calculating its projectile, muzzle
animation and positioned report sound. Infantry sharing a type can stand and crawl
independently. [Upstream stance and rank selection](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLH.cpp#L17-L90)

## Warhead payout

`ShowMeTheMoney` on a `[WarheadType]` credits the attacking house every time that warhead's
area damage runs, before any victim is chosen:

```ini
[MONEY]
CellSpread=2
ShowMeTheMoney=250
```

A negative value charges the house instead. The payout happens once per area damage, so a
CellSpread explosion does not pay per victim. It needs an attacking house: an area damage
without one pays nothing.

Kratos runs it from its `MapClass::DamageArea` hook (`0x489280`, the payout at `0x489286`,
[source](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/MapExtHook.cpp)): `VERA`
reads the key into `WarheadType::show_me_the_money` and pays at the start of
`world_receiver::collect_area_at`, the shared `0x489280` entry, so direct callers, damage
transactions and a bullet's detonation all pay. The floating `+$` text is not ported: VERA
has no damage-text owner, so `ShowMeTheMoneyDisplay` is not read and does not turn the
switch on.

## Anti-air-only projectile

`AAOnly=yes` on a `[ProjectileType]` section (the bullet) refuses every shot at a target that
is not in the air:

```ini
[MissileAA]
AA=yes
AAOnly=yes
```

Kratos runs the check at its `TechnoClass_CanFire` hook (`0x6FC339`, whose refusal returns
`0x6FCB7E` = ILLEGAL): the shot stops when the target is not in the air, the firer's
`LandTargeting` is not `1` (`Land_Not_OK`, which the original refuses on land) and the
projectile has `AA=yes`. Without `AA=yes` the key does nothing, as in Kratos
([source](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/Status/CanFireCheck.cpp)).

VERA reads the key into `ProjectileType::aa_only` and answers it in `sim::combat::fire_error`,
beside the Phobos and Ares arms of the same hook. It is one flag on a type the original already
has, so it lives in that type's reader instead of a module of its own.

## Weapon money gate

`NoMoneyNoTalk` on a `[WeaponType]` keeps the shot from starting until the firing house holds
that much money; a negative value refuses while the house holds more than its magnitude:

```ini
[GoldShell]
NoMoneyNoTalk=1000
```

`DontNeedMoney=yes` on the same section skips the test. The value is read every time the shot
is asked for, so a house that earns the money can fire on the next attempt.

Kratos runs it in `TechnoStatus::CanFire_CheckWeapon` at its `TechnoClass::CanFire` hook
(`0x6FC339`, refusal `0x6FCB7E` = ILLEGAL), and its AE can supply the value instead
(`src/Ext/TechnoType/Status/CanFireCheck.cpp`). VERA reads the two weapon keys inside
`kratos_read` and answers them in `sim::combat::fire_error` beside the other arms of that
hook. A Kratos AttachEffect `NoMoneyNoTalk` also supplies the value: when the weapon itself has
no `NoMoneyNoTalk`, the firer's folded AE maximum is used.

## Frozen types

`Wreck=yes` on a `[TechnoType]` marks a type as an unusable wreck: it never moves, never looks
for a target and never spins its turret.

```ini
[HTNK_HULK]
Wreck=yes
```

In Kratos the key is one of three sources of a per-techno `Freezing` byte
(`src/Ext/TechnoType/Status/Freeze.cpp`), next to a live `Freeze` script and a
`VectorFreezeActive` latch. `Freezing` then clears the techno's targets and stops it every
update (`TechnoStatus::OnUpdate_Freeze`), answers yes to `TechnoClass::IsUnderEMP` (`0x70EFD0`),
and makes the engine's locomotion and facing hooks refuse to advance it (`0x4CCBB3`, `0x54AED0`,
`0x6622E0`, and the turret-spin arm at `0x736A95`).

VERA derives the status from the type in `rules::kratos_freeze`, which is exact for `Wreck`: a
wreck is frozen for as long as it exists, so no per-unit flag or save field is needed. The
per-unit sources will arrive with their own owners and add a runtime input there rather than a
second status. Three owners read it today:

- `world::object_turn` — the ground and air locomotor Process return before doing any work, so
  the object keeps its coordinate, heading and pending route;
- `world::techno_ai::target_scan` — the object neither scans for a target nor retaliates;
- `movement::turret::facing_update` — a `TurretSpins` type skips the spin arm, exactly as the
  `0x736A95` hook's jump to `0x736AD5` does, so the ordinary idle path still runs.

RESIDUAL: `TechnoClass::IsUnderEMP` is not gated, so code that asks that one predicate directly
(EMP sparkles, deploy, navcom) still sees the object as operable. The movement arms above cover
every place the original refuses to advance a frozen techno, which is what the key is for.

## Animation damage takeover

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
and VERA falls back to the stock water presentation (see the Phobos residual
below). Kratos also skips Phobos' multi-effect bullet warhead animation path and
creates one animation; VERA does the same while Kratos is on. The pre-update
timer/creator latch runs once the animation's type is a damage candidate, so an
animation switched by `Next=` from a non-candidate type into a candidate type
starts that state on the new type's first update rather than from construction.

## Allow AI attack friendlies

`[CombatDamage] AllowAIAttackFriendlies=` (boolean, default no) stops a computer house's
`TechnoClass::AI_Update` from force-clearing a target that belongs to an ally. It does not make
target scans pick allies; it only lets an already selected allied target stay assigned.

```ini
[CombatDamage]
AllowAIAttackFriendlies=yes
```

Kratos defines it on `CombatDamageData` (`src/Ext/Common/CommonStatus.h`, default false) and
hooks `TechnoClass_Update_NotHuman_ClearTarget_Stand` at `0x6FA45D`
(`src/Hooks/StandExtHook.cpp`). With the switch on, control jumps to `0x6FA472`, skipping the
`Assign_Target(NULL)` at the tail of the computer-house drop (`0x006FA30C..0x006FA46C`). VERA
reads the key in `rules::kratos_ai_attack_friendlies` (inside `kratos_read`, so its presence
turns Kratos on in Auto) and skips the drop in `world::techno_ai::allied_target_drop_step`.
The separate Kratos Stand condition on the same hook is not ported.

## Debris water behavior, animation damage and VXL debris

Kratos changes how bouncing animations landing on water behave, takes over landing-animation damage
through `Explosion_Damage`, and changes how VXL debris is produced. `[CombatDamage]`
`AllowDamageIfDebrisHitWater=` and `AllowAnimDamageTakeOverByKratos=`, `[AudioVisual]`
`AllowMakeVoxelDebrisByKratos=`, and the ART keys `WakeAnimOnWater=`,
`ExpireAnimOnWater=`, `Weapon.AllowDamage=` and `Warhead.PlayAnim=` can turn Kratos on in Auto;
`Weapon=` and `Damage.Delay=` are shared with Ares and do not select Kratos on their own.

```ini
[CombatDamage]
AllowDamageIfDebrisHitWater=yes
AllowAnimDamageTakeOverByKratos=yes

[AudioVisual]
AllowMakeVoxelDebrisByKratos=yes

[MET]
WakeAnimOnWater=WAKE
ExpireAnimOnWater=SPLASH
Weapon=MYWEAPON
Weapon.AllowDamage=no
Warhead.PlayAnim=no
```

`AllowDamageIfDebrisHitWater=` (default yes) lets an animation landing on water deal damage through
`Explosion_Damage` (by default its own `Damage=` and `Warhead=`, or the `Weapon=` path below), with
the landing animation's house as the source and without the warhead flash. With `no` the Kratos
water branch still picks the wake and splash animations below, but skips the damage takeover.
`AllowAnimDamageTakeOverByKratos=` (default yes) controls the `Explosion_Damage` takeover: the
water hook (`0x423CD5`) only calls it when both this switch and `AllowDamageIfDebrisHitWater=` are
on; the dry-landing hook (`0x423E7B`) checks this switch alone and otherwise keeps the stock
landing damage path. Turning either switch off still spawns the water wake and splash. When Phobos
is enabled, the Phobos water hook runs first (`0x423CC7` skips Kratos' `0x423CD5`), so these Kratos
water settings are inactive. Upstream, Phobos' `AnimType` water keys (`ExplodeOnWater=`,
`WakeAnim=`, `SplashAnims=`, `SplashAnims.PickRandom=`) take over there, but VERA currently ports
only the same-named `VoxelAnimType` keys and not the Phobos `AnimType`/`AnimClass` water path, so
enabling Phobos in VERA falls back to stock water behavior; this is a known residual.

`WakeAnimOnWater=` and `ExpireAnimOnWater=` are read in an `[AnimType]` ART section.
`none` or an empty value restores the stock fallback (`[General] Wake=` and the
`[CombatDamage] SplashList=` entry), and an unknown animation name plays nothing rather
than falling back. Kratos always plays the wake, including for `IsMeteor=yes`, and both
spawned animations inherit the landing animation's owner house; the splash is lifted by
3 leptons. The keys also turn Kratos on in Auto from ART alone.

Kratos' `0x469C46` hook (when Phobos is off) gives the animation selected by a warhead's
`AnimList=`/`SplashList=` its ownership: `Owner=` comes from the bullet's retained firing house,
and when the firing unit is still alive at detonation it is also stored as the animation's
`pCreater`. A landing `Explosion_Damage` passes that still-live `pCreater` as the attacker object
to the area damage or the `Weapon=` bullet (a dead `pCreater` is dropped as Kratos' `IsDead` rule
does); if the firer died but the bullet retained its firing house, the animation still keeps its
owner house.

`Explosion_Damage` reads the ART `Damage=` and `Warhead=` keys and supports Kratos'
`Weapon=`, `Weapon.AllowDamage=` and `Warhead.PlayAnim=`:

- `Weapon=` looks up an **already registered** weapon by name through `WeaponTypeClass::Find`; it
  does not allocate a weapon type. A missing weapon, `Warhead=` or `Projectile=` logs a warning
  and returns without falling back to the animation's `Warhead=` branch.
- Damage defaults to the animation's `Damage=`; `Weapon.AllowDamage=yes` uses the weapon's
  `Damage=` instead. A zero initial damage returns immediately unless `Weapon.AllowDamage=` is on.
  The weapon path detonates once with the landing animation's house as source and the still-live
  `pCreater` as the attacker object (`Bright` is the landing flash or the weapon's `Bright`) and
  does not run the animation's area-damage branch.
- Without `Weapon=`, the animation's `Warhead=` and damage run as area damage with the landing
  animation's house as source and the still-live `pCreater` as the attacker object; the warhead
  flash is off for water landings and on for dry landings.
  `Warhead.PlayAnim=yes` then selects and constructs the warhead animation through
  `SelectDamageAnimation`; that animation has no owner house.

`AllowMakeVoxelDebrisByKratos=` (default yes) makes Kratos' `PlayExpandDebirs` own VXL
debris for both dying technos (`0x702299` hook) and warhead detonations (`0x469D5C`
hook, only when the warhead has `DebrisTypes=`). The piece budget is
`RandomRanged(MinDebris, MaxDebris)` inclusive, with a negative minimum clamped to 0
and a maximum below the minimum raised to it. Entries pair `DebrisTypes[i]` with
`DebrisMaximums[i]` up to the shorter list:

- when the raw maximums sum to at most the budget, every typed piece is created first
  (a negative cap creates zero) and the remainder is `budget - raw maximum sum`, which draws
  uniformly from `[General] MetallicDebris=`, each metallic animation owned by the dying or firing
  house; a negative cap therefore increases the metallic remainder;
- when the raw maximums sum above the budget, each piece picks a type weighted by its
  `DebrisMaximums[i]` value (a nonpositive value has weight one); the first hit on an entry always
  creates one piece even when its cap is zero or negative, later hits create until the raw cap is
  reached, and an exhausted pick retries the same slot.

The techno hook resumes the game's SHP debris arm with the same budget, so a type with
`DebrisAnims=` still plays those animations. The warhead path owns the bullet debris only
when Phobos is off and `DebrisTypes=` is non-empty; otherwise the Phobos or stock arm runs.
While Phobos is on, its `0x469D1A` warhead hook skips the stock block containing Kratos'
`0x469D5C` hook, while dying technos still enter Kratos at the shared `0x702299` hook
(after Phobos' transported gate). Source:
[AnimExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/AnimExtHook.cpp),
[AnimStatus.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/AnimType/AnimStatus.cpp),
[AnimDamageData.h](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/AnimType/AnimDamageData.h),
[ExpandAnimsManager.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Common/ExpandAnimsManager.cpp),
[TechnoExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/TechnoExtHook.cpp) and
[BulletExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/BulletExtHook.cpp).

RESIDUAL: Kratos' SHP-debris owner hooks (`0x7024B0`, `0x70256C`, `0x469EB4`) are
not ported, so stock SHP debris keeps no owner house; the ported animation owner
hooks are `0x423991` (BounceAnim), `0x423E75` (ExpireAnim), `0x423F8C` (Spawns),
`0x4242E1` (TrailerAnim) and `0x469C46` (warhead-anim Owner and `pCreater`).
A malformed list whose sum of positive maximums cannot cover the budget stops
after a bounded number of retries instead of looping forever, and the metallic
spillover caused by negative caps also has a bounded limit.

## AttachEffectTypes

Kratos AttachEffectTypes has no standalone registry: any rules section with a non-zero
`Duration` and effect keys can be an AttachEffect definition. VERA reads the core fields in
`src/rules/kratos_attach_effect.rs` following `AttachEffectData.h`, `EffectData.h` and
`AttachEffectScript.cpp` (`Duration`, `HoldDuration`, `Delay`, `RandomDelay`, `InitialDelay`,
`InitialRandomDelay`, `Next`, `Group`, `Cumulative`, `MaxStack`, `ResetDurationOnReapply`,
`AttachWithOutTypes`, `AttachOnceInTechnoType`, `Inheritable`/`DiscardOnTransform`, and
more), and keeps each entity's instance list, delays, lifetime, groups and folded status cache
in `src/sim/kratos_attach_effect.rs`.

Attach sources:

- `[TechnoType]` `AttachEffectTypes=` and `AttachEffectTypeN` groups seed once on the object's
  first Kratos frame;
- warhead `AttachEffectTypes=`, `AttachToSource=`, `GetEffectTypes=`,
  `CellSpread.MaxAttachTechno=`, `AffectShooter=` and `AffectInAir=` run at the
  `MapClass::DamageArea` hook (`0x489280`) in distance order;
- weapon `Feedback.AttachEffects=` / `Feedback.AttachChances=` /
  `Feedback.AttachToTransporter=` feed effects back to the firer or its transport on firing;
- `Status.RangeCell`/`RangeMultiplier` add to the `In_WeaponRange`/`In_Range` range math.

Wired effect/status modules: `Status.FirepowerMultiplier`, `ArmorMultiplier`,
`SpeedMultiplier`, `ROFMultiplier`, `RangeMultiplier`, `RangeCell`, `Cloakable`,
`ForceDecloak`; `Weapon.Disable`; `NoMoneyNoTalk` supply; `Freeze.Enable`; `DamageSelf`
(`Damage`, `ROF`, `Warhead`, `IgnoreArmor`, `FirepowerMultiplier`, `Peaceful`,
`TriggeredTimes`); `DestroySelf` (`Delay`, `Peaceful`, `InTransport`); `Immune`
(`AntiWarheads`, `AcceptWarheads`, `Radiation`, `Poison`, `PsionicWeapons`, `EMP` plus
`MindControl`/`Berserk`, `Psychic`, `Chrono`, `EMP` and parasite immunity predicates; a target's `AntiWarheads`/`AcceptWarheads` and `Temporal`/`IsLocomotor` immunities also refuse weapon targeting/fire in `CanFire` —
the "no effect on same side as firer" immunity particles remain unwired); the top-level
health-percentage activation band (`ActiveWhenHealthPercent`/`DeactiveWhenHealthPercent`
pauses/resumes the effect and skips status folding); `Transform` (`Transform.Type`
switches the unit type while active and restores the original type on end/death); `Counter` / `CountTrigger`
(`Mark`, `Num`/`Max`/`Min`, `ReactionMode`/`Reaction.*` shield and hit-point consumption in the
damage receiver, `RemoveWhenNums`); `Stack` (`Watch`, `WatchMission`, `Level`/`Condition`,
attach/source-get and remove actions); `Ammo` / `AmmoTrigger` (`Num`/`NumType`/`NumFromSource`,
`Action`, `ResetNum`, `RemoveWhenNums`, hit reaction); `Copy` (`From`, `Watch`, `AttachTo`,
`AttachFrom`, `Cut`, `Delay`, `TriggeredTimes`) and `Trace` (watch filtering, attach lists,
target/source/initial-source removal, `AttachTo`/`AttachFrom`, `Delay`, `TriggeredTimes`);
`Vampire` (attacker heal from real damage with chance/filter/`TriggeredTimes`),
`BodySpin` (`Speed`, `SweepPeriod` body-heading sweep), `DamageReaction`
(`Evasion`/`Reduce`/`Fortitude`/`Prevent` with chance, delay, `TriggeredTimes`,
triggered attach effects and `Anim`/`AnimFLH`/`AnimDelay` response animations) and
`DamageControl` (priority-ranked evasion add/mul and reduce/fortitude modifiers,
prevent with regroup, per-frame counters, triggered attach effects and
`Anim`/`AnimFLH`/`AnimDelay` response animations) before armor/verses; `Revenge` (`DamageSelfPercent`, `DamageEnemyPercent`, `DamageSourcePercent`,
`Realtime`/death end, `FromSource`/`ToSource`, `ActiveOnce`, chance/warhead filters,
triggered AE on the revenge target, and `WeaponIndex` / custom weapon list `Types`
firing at the revenge target through a follow-up at damage end) on real damage; `TurretSpin` (`Speed`/`SweepPeriod`
turret-heading sweep) and `Broadcast` (`Rate`-paced range scan attaching `Types`/`GetTypes`
with filters, distance ordering and `MaxAttachTechno`); `Teleport` (`MoveTo`/`Offset`
facing-relative FLH, `RangeMin`/`RangeMax`, `Distance`, `Delay`, `ClearTarget` and
`TriggeredTimes` relocate the host), `Scatter` (first converts `MoveToFLH` into a
destination cell, then pushes the scatter follow-up), `BlackHole` (per-frame
`Range`/elite `EliteRange`/filter/distance scan pulling non-host units toward the host with
`CaptureSpeed`, `FullAirspace`/`ClearTarget`), `GiftBox` (on host death or when health
falls to `OpenWhenHealthPercent`, after `Delay`/`RandomDelay`, spawns gifts from
`Types`/`RandomType`/weights, `Chances`, `Nums`, `Dynamic`/`DynamicFromSource`, with
`OnlyOpenWhenMarks`, elite `EliteTypes` switching with delay recomputation, `RandomRange` random-cell placement
and forced host cell when `RandomRange<=0`, `Remove`/`Explodes` cleanup,
`HealthNumber`/`InheritHealthNumber`/`IsTransform` health inheritance and transform-forced
inheritance, `InheritExp`/`InheritAmmo`/`InheritROF`/`InheritAE` (including `RemoveEffects` and surviving-AE transfer),
`ForceMission`, `InheritTarget` (inherits target and mission when attackable), `RealCoords` (releases at host coords, i.e. a building's foundation centre), `RandomToEmptyCell`/`EmptyCell` occupancy checks with fallback to the host cell when no candidate is clear, scatter when no destination exists, and selection synchronization from the host); `Host` (shares the spawn path and
forces `Remove=no`, `Destroy=no`, `EmptyCell=yes`, default `RandomRange=1`, and disables
passenger/ROF/ammo/AE inheritance per `HostData`), `DestroyAnim` (plays
the configured `Types`/`Random` animation on host death) and `AttackBeacon`
(`Rate`/`TriggeredTimes`-paced scan of idle/guard units in range, recruiting them by
base or `EliteData` `Types`/`Nums`/`Rate`/`RangeMin`/`RangeMax`/`Force`/`Count`/`TargetToCell`
and total `Count` to attack the host or its cell; marks recruited units with
`AttackBeaconRecruited` and clears their forced target after their next shot; defaults to the
host's own house and deactivates on civilian hosts; uses 3D lepton distance with
0.5x scaling for airborne aircraft, and filters candidates with `SelectWeapon` +
warhead-armor versus + `GetFireError` `CanAttack`), and `Animation` (plays
`ActiveAnim` at start, keeps `IdleAnim` alongside the host and retires it synchronously
on end, then plays `DoneAnim`; the slot `Offset` rotates with the host's body
facing, `IsOnWorld` fixes it to the world axes, and `IsOnTurret` adds the art
`TurretOffset` and rotates with the turret facing; `Anim.Idle.RemoveInCloak` (default on) kills the idle animation while the host is
cloaked or transitioning and recreates it when visible; `Anim.Idle.TranslucentInCloak`
(with `RemoveInCloak=no`) fades the idle animation to translucent while cloaked and
restores it on uncloak; and `Anim.Idle.Visibility` filters the idle animation against
the local viewer by `OWNER`/`ALLIES`/`ENEMIES`/`NONE` relation),
`DamageSelf.WarheadAnim` (plays the warhead's impact animation on each trigger) and
`DamageSelf.Decloak` (without it a cloaked host takes direct health loss instead of
`ReceiveDamage` unless the hit is lethal; with it damage uses the normal receiver),
`DamageSelf`/`BlackHole` `Powered`/`DeactiveWhenCivilian` gates (`BlackHole` advances its
cooldown before the civilian check, as upstream does), base `Dynamic`/`DynamicFromSource`
filling both base and elite gift lists for `GiftBox`/`Host` (overriding `EliteTypes`),
`Feedback` `DeactiveWhenCivilian` filtering of Civilian-side shooters, and `FireSuper` (after a successful shot triggers configured SuperWeapons with base or elite
`WeaponIndex`, `Reload`, `ToTarget`, elite `EliteTypes`/`EliteChances`/`EliteRealLaunch`,
`Chances`, `RealLaunch`, `TriggeredTimes` and civilian gating; a
non-`RealLaunch` charge is forced charged before the stock `Launch` consumes it),
`AutoWeapon` (when `WeaponIndex` is set uses the shooter's own weapon slot, otherwise selects from `Types` / elite `EliteTypes` with `RandomTypesNum`/`RandomWeights`, and fires through `AttachFire::FireCustomWeapon`; `FireToTarget=yes` uses the host's current target, while default `FireToTarget=no` fires at a fake point target at the exact world coordinate derived from `TargetFLH` (not the cell centre; overridden by `FireFLH + MoveTo` when `MoveTo` is non-zero), and range, aiming and impact all use that standalone point target; `FireFLH` (elite `EliteFireFLH`) replaces the custom launch point through Kratos `AttachFire`'s FLH coordinate resolution — buildings rotate by `PrimaryFacing` only, other units compose the locomotor matrix, ART `TurretOffset` and turret-minus-body angle; `IsOnTarget=yes` rotates that FLH around the target coordinate by the shooter-to-target direction (elite `EliteTargetFLH`/`EliteMoveTo` override the target FLH); `LaunchFromProjectile=yes` on an AE attached by a warhead with a non-empty detonation coordinate launches the custom weapon from that warhead location and skips the FLH resolution (the instance records `FromWarhead`/`WarheadLocation`); `IsAttackerMark=yes` switches the shooter between host-attacks-source and source-attacks-host by `ReceiverAttack` and ends the AE if the source dies; `ReceiverOwnBullet=no` credits the shot to the AE source's house instead of the shooter's, and `AttackFromSpawnOwner=yes` replaces that attacker house with a live spawn owner when the attacking object has one; keeps a per-AE per-weapon-ID ROF timer and ends on `FireOnce` after launch), `ExtraFire` (on each successful host shot fires the configured extra weapons from `ExtraFire.Primary`/`Secondary` or the `ExtraFire.WeaponN` slot map when `WeaponCount>0`, including elite `ElitePrimary`/`EliteSecondary`/`EliteWeaponN`; keeps a per-instance per-weapon ROF timer governed by the weapon's `AttachFire.UseROF`/`CheckROF`, and honours `AttachFire.CheckRange`, `AttachFire.OnlyFireInTransport`, `AttachFire.UseAlternateFLH` and `AttachFire.Feedback` (firing at the host itself); custom fire applies the `AttachFireData` target gates before firing (`CheckAA`/`CheckAAOnly`/`CheckAG`/`CheckVersus`, `OnlyFireWhenHP`/`OnlyFireWhenTargetHP`, `AffectTerrain`/`AffectCell`, `AffectTypes`/`NotAffectTypes`, category/house/mark filters), and `CheckRange` adds the shooter's `AirRangeBonus` against air targets; custom shots go through `AttachFire::FireCustomWeapon` and skip `TechnoClass::Fire`, so they do not re-enter `ExtraFire`; `ExtraFire.PrimaryFLH`/`SecondaryFLH`/`WeaponNFLH` replace the custom launch point using the same slot rules, and `PrimaryOnTarget`/`SecondaryOnTarget`/`WeaponNOnTarget` rotate that FLH around the target by the shooter-to-target direction, `PrimaryOnBody`/`SecondaryOnBody`/`WeaponNOnBody` keep it on the body heading and skip `TurretOffset` and the turret turn (`GetFLHAbsoluteCoords(..., isOnTurret = !isOnBody)`), with `WeaponCount>0` using only a configured `WeaponNFLH`; FLH data follows upstream: an enabled base FLH initializes both base and elite (elite then overrides elite), and a disabled rules FLH falls back to the ART `ExtraFire.*FLH` keys of `WhoIsShooter(pTechno)`, the outermost transport; with `UseAlternateFLH=yes` an embarked host substitutes the transport type's ART `AlternateFLH0..4` for its 1-based `Passengers.IndexOf` cargo position 1–5, while `OnTarget` keeps the originally selected FLH mode; `AttachFire.RadialFire`/`RadialAngle`/`RadialZ` fan every custom-weapon `Burst` shot around the firing facing via `RadialFire::GetBulletVelocity` (`RadialZ` adds the vertical tilt), and without `SimulateBurst` all `Burst` shots launch in the same frame; with `SimulateBurst` a `Burst>1` custom weapon is queued and released one step at a time on `AttachFire.SimulateBurstDelay`, with `SimulateBurstMode` 0/1/2/3 FLH Y mirroring (mode 3 fires mirrored pairs each step) and shooter/target/range/AA rechecks before every release), `OverrideWeapon` (replaces the fired weapon on the host's real Fire and `Fire_Death_Weapon` paths using the last active AE's `Types`, picking among multiple candidates with `Weights` and the inclusive `MakeTargetPad`/`Hit` semantics; honours `Index` slot filtering, `Chance`, elite `EliteTypes`/`EliteWeights`/`EliteIndex`/`EliteChance` overrides and the `UseToDeathWeapon` death-weapon-only gate; `AttachFire::FireCustomWeapon` custom weapons bypass `TechnoClass::Fire` and are not replaced), `Broadcast` (uses base/elite data by host
veterancy with power-off/civilian gating), and `Deselect` (deselects the host and rejects
selection admission while active), and `Paintball` (folds the active
state's `Color`/`IsHouseColor`/`ChangeColor`/`ChangeBright`/`BrightMultiplier`
and source house; SHP and VXL body draws use it to override the RGB565 colour
word and scale brightness via `GetBright` while not berserk or
iron-curtained/invulnerable, resolving `IsHouseColor` from the source house's
laser colour first and falling back to the host owner);
attach preconditions implement `PenetratesIronCurtain` (rejects attachment to a host
under an active curtain/invulnerability unless set) and `AttachNeedMoney`/`ReceiverNeedMoney`
(both read the source house's available money: positive requires at least the threshold,
negative rejects money above its absolute value); `Stand` (spawns the stand unit in the AE
source house from `Stand.Type`, placed at the `Stand.Offset` FLH offset rotated by
`Stand.Direction` in 16ths, follows the host's live position and facing each frame with
`LockDirection`/`FreeDirection`, syncs the owner via `SameHouse` when `ReceiverOwn` or
`IsVirtualTurret`, supports `SameAmmo` and `PromoteFromMaster`/`PromoteFromSpawnOwner`,
syncs `ForceAttackMaster`, `AttackSource`, `SameTarget`/`SameLoseTarget`, `Targeting` LAND/AIR
gates and `MobileFire` stop/guard missions, splits incoming damage or repair by
`DamageFromMaster`/`DamageToMaster` (`AllowShareRepair`), zeroes incoming damage on
an `Immune` stand, and reads warhead `IgnoreStandShareDamage` to skip sharing, debits one round from the master and restarts its reload clock on a `UseMasterAmmo` stand shot, refuses selection of a `VirtualUnit` stand, redirects selection to the master with `SelectToMaster`, redirects a stand kill's experience to the trainable master by `ExperienceToMaster` (skipping the stand's own native award), and redirects that award and the death weapon's bullet ownership to the living spawn owner under `ExperienceToSpawnOwner` when the master is spawned; the master's `Guard`/`Stop` commands are forwarded to living, unselected, same-owner stands (`Guard` issues AreaGuard on the stand's own current cell, `Stop` issues IDLE); attaches `AttachEffects`/`AttachEffectsFromMaster`/
`AttachEffectsFromSource`/`AttachEffectsFromSpawnOwner`, removes the stand on effect end or
pause, explodes or disappears on host death per `ExplodesWithMaster`, and on a
`MissileSpawn=yes` rocket's detonation immediately removes the Stand (exploding
when `ExplodesWithMaster=no` and `Explodes`/`ExplodesWithRocket` is on, otherwise
disappearing peacefully); `Stand.SameTilter`
copies the host's tilt rotated by the facing difference and clears the stand's own angular
rates, `Stand.StickOnFloor` snaps a non-jumpjet stand to its own cell floor while its host
is grounded, `Stand.RemoveAtSinking` removes the stand when the host sinks, and a sinking or
crashing host clears the stand's target and puts it into Sleep; `SameMoving` (also the
branch `IsTrain` takes) aligns a non-train stand's body facing to the moving host's current
facing when its anchor location changed, advances its body animation counter every
`WalkRate` frames, sets `StandIsMoving` and the Walk `IsReallyMoving`/Mech `IsMoving`
byte, and clears those flags when the host stops; SHP Unit drawing reads `StandIsMoving`
to bypass the moving gate; building and non-building stands run
`UpdatePlacement(Remove)` on spawn and every sync to leave cell occupancy lists (Structures
use the building Mark(REMOVE) transaction to release every multi-cell foundation cell; no
cell occupation, blocking, or cell-based targeting/splash), while `Stand.SamePassengers` remains a
no-op matching upstream's commented-out block; `Stand.Offset` shares
the `IsOnWorld`/`IsOnTurret` rotation rules; `Stand.ZOffset` replaces the
Ground YSort key with the master's render coords plus `2 * ZOffset` (plus the master building's
max `YSort` + 16 when `ZOffset >= 0`), orders negative-offset Air Stands before their master and
non-negative ones after it, and makes non-`IsTrain` Drive/Walk/Mech/Hover/Ship Stands follow
their master's current display layer (resubmitting on layer changes while `IsTrain` keeps its own
layer and ordinary keys); the `FootClass::GetZAdjustment` hook returns the master's ZAdjustment
for a non-`IsTrain` Stand, adding 3 for a building master when `ZOffset < 0`, otherwise
`-AdjustForZ(stand Z)`, the minimum building-animation `ZAdjust` (including turret slot 9) and -14;
`IsTrain` train cabins are supported: the host uses its own `StandTrainCabinLength` (default 512,
non-positive treated as 512) as the cabin spacing, records a trail mark of its current coordinate and
facing at the front whenever it moves more than `min(16, spacing)` leptons, and drops the oldest
mark without advancing total mileage when the mark count exceeds `(AE instance count + 1) * spacing`;
train Stands keep a shared increasing mark cursor in child order, pick the mark at least one cabin
spacing along the trail (falling back to `Stand.Offset` when no mark exists), and take that mark's
coordinate and facing; attaching a train AE orders children per `CabinHead`/`CabinGroup`
(`CabinHead=no` inserts at the front by default, `CabinHead=yes` appends, and with `CabinGroup>=0`
a non-head child goes before the first same-group child while a head child goes before the last
same-group child), so successive cabins occupy successive trail marks).

Residual: the remaining effect/status modules are parsed into `KratosAeType` but their
runtime consumers are not wired (`ECM`, `Info`, `Pump`,
`AntiBullet`, `Vector`, the "same side as firer" immunity particles, bullet-target
attachment and `EffectData` dynamic activation gates such as `AffectWho` and
`Powered`/`DeactiveWhenCivilian` on modules still waiting to be wired); `AttachFire.SimulateBurst` is wired, but Kratos `TrajectoryData.ReverseVelocity` (which sets the initial `FlipY` sign) is not parsed yet, so the initial mirror is always `+1`; `GiftBox` `InheritPassenger` (upstream v0.2.4 only parses/serializes it and uses it as a Host default, with no runtime consumer); `DamageReaction`/`DamageControl` DamageText UI is not wired (their `Anim`/`AnimFLH`/`AnimDelay` response animations now play). Reflected damage uses the
direct-damage follow-up path with the C4 warhead and `ignore_defenses` rather than gamemd's
no-warhead `TakeDamage(amount, crewed)` call. Most of their keys are already parsed into the
data model but not consumed yet.

Sources:
[AttachEffectData.h](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/AttachEffectData.h),
[AttachEffectScript.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/AttachEffectScript.cpp),
[AttachEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/ObjectType/AttachEffect.cpp),
[Finder.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Helper/Finder.cpp),
[Weapon.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Helper/Weapon.cpp),
[ImmuneEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/Effect/ImmuneEffect.cpp),
[DamageSelfEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/Effect/DamageSelfEffect.cpp)
and
[DestroySelfState.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/StateType/State/DestroySelfState.cpp).

## Original project and authors

VERA20K implements the behavior in Rust. It does not load `Kratos.dll` and does not redistribute
Kratos binaries; each ported piece is translated from the Kratos source named beside it.

This product includes software developed by the Kratos Authors.

[Kratos PP](https://github.com/ChrisLv-CN/KratosPP) is the C++ port of **DPKratos**, created by
**双杀步枪 (ChrisLv_CN)** (developer), with **艾木魁 (M.Kenosis)** (design) and
**冲冲冲14782** (testing). It builds on **Xkein**'s
[DynamicPatcher](https://github.com/Xkein/YRDynamicPatcher), and credits the Ares and Phobos
developers. Kratos PP is licensed under the LGPLv3
([license](https://github.com/YuriPlanet/vera20k/blob/main/LICENSES/KratosPP.txt)), which
VERA20K's GPLv3 combined work keeps.

The features ported here originate with:

- Infantry firing offsets (`CrawlingFLH`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/CrawlingFLH.cpp` and `CrawlingFLHData.h`.
- Warhead payout (`ShowMeTheMoney`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Hooks/MapExtHook.cpp`.
- Anti-air-only projectiles (`AAOnly`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/Status/CanFireCheck.cpp`.
- Weapon money gate (`NoMoneyNoTalk`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/Status/CanFireCheck.cpp`.
- Frozen types (`Wreck`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/Status/Freeze.cpp` and
  `src/Hooks/TechnoExtHook.cpp`.
- Animation damage takeover (`AllowAnimDamageTakeOverByKratos`, `Damage.*`, `Warhead.PlayAnim`,
  `Weapon.AllowDamage`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/AnimType/AnimStatus.cpp`, `src/Ext/Helper/Status.cpp`,
  `src/Hooks/AnimExtHook.cpp` and `src/Hooks/BulletExtHook.cpp`.
- AI attacking friendlies (`AllowAIAttackFriendlies`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/Common/CommonStatus.h` and
  `src/Hooks/StandExtHook.cpp`.
- Debris water behavior, animation damage and VXL debris (`AllowDamageIfDebrisHitWater`,
  `AllowAnimDamageTakeOverByKratos`, `WakeAnimOnWater`, `ExpireAnimOnWater`,
  `Weapon.AllowDamage`, `Warhead.PlayAnim`, `AllowMakeVoxelDebrisByKratos`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Hooks/AnimExtHook.cpp`,
  `src/Ext/AnimType/AnimStatus.cpp`, `src/Ext/AnimType/AnimDamageData.h`,
  `src/Hooks/TechnoExtHook.cpp`, `src/Hooks/BulletExtHook.cpp` and
  `src/Ext/Common/ExpandAnimsManager.cpp`.
- AttachEffectTypes core and the implemented effect modules -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/EffectType/AttachEffectData.h`,
  `src/Ext/ObjectType/AttachEffect.cpp`, `src/Ext/Helper/Finder.cpp`,
  `src/Ext/Helper/Weapon.cpp`, `src/Ext/EffectType/Effect/ImmuneEffect.cpp`,
  `DamageSelfEffect.cpp` and `src/Ext/StateType/State/DestroySelfState.cpp`.

## VERA20K porting credits

The Rust ports are individual VERA20K contributions; GitHub usernames name the merged pull
requests that carried each chain:

- **1372704087** — the Kratos switch, the prone firing offset (`CrawlingFLH`), the warhead
  payout (`ShowMeTheMoney`), the anti-air-only projectile (`AAOnly`), the weapon money gate
  (`NoMoneyNoTalk`), frozen types (`Wreck`), animation damage takeover, the AI friendly-target
  switch (`AllowAIAttackFriendlies`), and debris water behavior/VXL debris
  (`AllowDamageIfDebrisHitWater`, `WakeAnimOnWater`, `ExpireAnimOnWater`,
  `AllowMakeVoxelDebrisByKratos`), and the AttachEffectTypes core.

简体中文：[Kratos 扩展支持](../zh-CN/kratos.md) · [扩展支持与原作者](../zh-CN/credits.md).

## Adding a piece

A ported piece reads its keys inside `kratos_read`, which marks those reads as a Kratos
reader's; the switch then counts a key that no other reader found. The keys, their defaults
and their clamps come from Kratos PP and from `gamemd.exe` where Kratos hooks it, not from a
list; the address of the native site goes next to the Rust. A game without the key keeps the
native path.

### One piece, one module

Put a piece’s keys, defaults and decision in `src/rules/<ext>_<feature>.rs`, with
tests in `<ext>_<feature>_tests.rs`. Its reader follows the corresponding Kratos
`Read` method. The simulation uses the decision where it needs that value.

For example, `kratos_crawling_flh.rs` implements `Ext/TechnoType/CrawlingFLHData.h`.
Its reader fills `WeaponOffsets.crawling` and `WeaponOffsets.elite_crawling`.
`get_weapon_record` asks a borrowed view for `flh(slot, elite, prone)`. Keeping both
fields in their original order preserves the player-save layout, which records
field names and types as well as their order.

Type-level data belongs in the shared `RuleSet` so all units of a type use the
same offsets at 20,000 units.
