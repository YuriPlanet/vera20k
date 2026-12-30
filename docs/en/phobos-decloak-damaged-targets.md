---
layout: default
title: "Optional Phobos warhead decloaking"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos warhead decloaking

Every VERA20K build contains this Phobos feature. The game's Phobos switch
turns it on when the rules, mode or map hold `DecloakDamagedTargets` in
`[General]` or on a warhead listed in `[Warheads]`, or `[General] Phobos=yes`.
With the switch off, damage keeps gamemd's unconditional `StartUncloaking(0)`.

When the switch is on, the warhead chooses whether a cloaked object it damages
starts to uncloak.

```ini
[General]                     ; rulesmd.ini
DecloakDamagedTargets=true    ; boolean, default yes

[SOMEWARHEAD]                 ; a [Warheads] entry
DecloakDamagedTargets=        ; boolean, defaults to [General]
```

The warhead key is a Phobos `Nullable<bool>`: `yes` and `no` override the
global, while an empty, `none` or invalid value leaves it to `[General]`.

## Native sites

- `TechnoClass::ReceiveDamage @ 0x00701900` calls virtual `+0xFC`
  (`0x00703850`, `StartUncloaking(0)`) at `0x0070281D` for every result that
  is not NowDead. When Phobos plays, `TechnoClass_ReceiveDamage_Decloak`
  (`0x00702819`) replaces that call and resumes at `0x00702823`: only a
  warhead whose value is yes uncloaks the object, and a warhead with no
  Phobos extension skips it. With the switch off the retail call stays,
  except for Ares's unaffected skip below.
- Phobos `ShieldClass::ReceiveDamage` uncloaks the shield's owner when the
  shield takes a positive hit after its `ReceivedDamage` clamps and the warhead
  allows it, before the native receiver body runs. A hit the shield fully
  absorbs still surfaces the owner; a heal never does. This runs only while
  the Phobos switch is on.
- When Ares plays beside Phobos, Ares's aftermath at `0x00702819` skips the
  native uncloak for a hit that leaves the object unaffected, so a fully
  absorbed hit surfaces the owner only through the shield.

Source: `src/Ext/Techno/Hooks.ReceiveDamage.cpp`,
`src/New/Entity/ShieldClass.cpp`, `src/Ext/WarheadType/Body.cpp` and
`src/Ext/Rules/Body.cpp`, by Starkku.

## Where VERA20K owns it

- `rules/warhead_type.rs`: the per-warhead `DecloakDamagedTargets`.
- `rules/ruleset/general.rs`: `[General] DecloakDamagedTargets`.
- `rules/ruleset/country_side.rs`: `RuleSet::decloak_damaged_targets_for`,
  which falls back from the warhead to the global.
- `sim/shield.rs`: `ShieldReceipt::shield_damage_positive`.
- `sim/combat/world_receiver.rs`: both uncloak calls, through
  `start_uncloaking_for_damage`, with the switch-off native path intact.

## Sensors of ships that leave

A Destroyer, submarine, Dolphin or Giant Squid counts the cells its
`SensorsSight=` covers, and cloaked enemies there are visible to its owner. When
such a ship is sunk, or changes owner, between two cells, the original takes the
circle back around the cell it has just entered. The far edge of the old circle
then keeps detecting for the rest of the match, with no ship near it.

With Phobos on, the circle is taken back where it was added (hooks `0x004DB36C`
for leaving the map and `0x004DBEE7` for a new owner, recorded at `0x004DE839`).
A ship that enters a cell moves its circle from there too (`0x004D8606`), and
leaves it alone if it already is in that cell. No key controls this. Without
Phobos the original's rule stays. VERA20K keeps it in `sim/sensor_lifecycle.rs`.

Phobos also moves the circle along with a ship that a Magnetron carries
(`0x0054C036`, `0x0054DAC4`). VERA20K does not do that yet: the circle stays
where the ship was picked up until it lands.
