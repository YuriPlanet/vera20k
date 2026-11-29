---
layout: default
title: "Optionaler Phobos-Sprengkopf-Selbstschaden"
lang: de
---

# Optionaler Phobos-Sprengkopf-Selbstschaden <a id="optional-phobos-warhead-self-damage"></a>

[English](../phobos-allow-damage-on-self.md) · [简体中文](../zh-CN/phobos-allow-damage-on-self.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Bauen Sie mit `--features phobos`, damit ein Sprengkopf das Objekt, das ihn abgefeuert hat, beschädigen kann, auch wenn der Typ dieses Objekts `DamageSelf=no` behält.

```ini
[General]                     ; rulesmd.ini
AllowDamageOnSelf=false       ; boolean, default no

[SOMEWARHEAD]                 ; a [Warheads] entry
AllowDamageOnSelf=            ; boolean, defaults to [General]
```

Der Sprengkopfschlüssel ist ein Phobos `Nullable<bool>`: `yes` und `no` überschreiben den globalen, während ein leerer, `none` oder ungültiger Wert ihn bei `[General]` belässt.

## Native Websites <a id="native-sites"></a>

- `MapClass::DamageArea @ 0x00489280` lässt den Schützen aus seiner Boden- und Brückendeckliste aus, es sei denn, der Typ des Schützen hat `DamageSelf=yes` oder der Gefechtskopf ist `[CombatDamage] CrushWarhead=` (`0x004896DD..0x004896FC`). Phobos `Explosion_Damage_DamageSelf` (`0x004896EC`) überspringt diesen Test zu `0x00489702`, wenn der Sprengkopf Selbstschaden zulässt.
- `BuildingClass::ReceiveDamage` gibt Null für den eigenen Schuss eines Gebäudes bei `0x00442262` zurück. Phobos `BuildingClass_ReceiveDamage_DamageSelf` (`0x0044224F`) überspringt diese Rückkehr zu `0x00442268` für einen zulässigen Sprengkopf.
- Die Luftphase von `DamageArea` im Einzelhandel nimmt den Schützen bedingungslos gefangen. Phobos `MapClass_DamageArea_AirDamageSelfFix` (`0x00489416`) ist eine bedingungslose Fehlerbehebung: Ein Flugzeug wird nur dann von seiner eigenen Explosion getroffen, wenn sein Typ über `DamageSelf=yes` verfügt oder der Sprengkopf Selbstschaden zulässt. `CrushWarhead=` spielt da keine Rolle. Jeder `phobos` Build wendet es an, sodass ein Flugzeug mit `DamageSelf=no` keinen eigenen Flächenschaden mehr erleidet.

Quelle: `src/Ext/WarheadType/Hooks.cpp`, `src/Ext/WarheadType/Body.cpp`, `src/Ext/Rules/Body.cpp` (der Schalter, von Starkku) und `src/Misc/Hooks.BugFixes.cpp` (der Luft-Fix, von NetsuNegi).

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/warhead_type.rs`: der Sprengkopf pro Sprengkopf `AllowDamageOnSelf`.
- `rules/ruleset.rs`: `[General] AllowDamageOnSelf` und `RuleSet::allow_damage_on_self_for`, die vom Sprengkopf auf das Globale zurückfallen. Ein Nicht-Phobos-Build antwortet mit Nein.
- `sim/combat/combat_aoe.rs`: die Boden-/Deck- und luftgestützten Quellenzulassungen.
- `sim/combat/receiver_call.rs`: Das Gebäude erhält die Selbstrückgabe des Präludiums.
