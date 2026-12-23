---
layout: default
title: "Optionaler Phobos-Sprengkopf-Selbstschaden"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionaler Phobos-Sprengkopf-Selbstschaden

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Alle Builds enthalten diese Phobos-Funktion; sie wird über den Phobos-Schalter aktiviert. Ein Sprengkopf kann das Objekt beschädigen, das ihn abgefeuert hat, auch wenn der Typ dieses Objekts `DamageSelf=no` behält.

```ini
[General]                     ; rulesmd.ini
AllowDamageOnSelf=false       ; boolean, default no

[SOMEWARHEAD]                 ; a [Warheads] entry
AllowDamageOnSelf=            ; boolean, defaults to [General]
```

Der Sprengkopfschlüssel ist ein Phobos `Nullable<bool>`: `yes` und `no` überschreiben den globalen, während ein leerer, `none` oder ungültiger Wert ihn bei `[General]` belässt.

Beide Schlüssel werden in jedem Build gelesen. Ein Schlüssel schaltet Phobos für dieses Spiel ein (`rules::phobos_switch`); `[General] Phobos=no` hält die ganze Funktion aus, auch wenn die Sektionen die Schlüssel tragen, und Retail-Regeln behalten die native `DamageSelf=no`-Sperre. Der Schalter kann auch von einem anderen Phobos-Schlüssel oder der Starteinstellung kommen.

## Native Websites

- `MapClass::DamageArea @ 0x00489280` lässt den Schützen aus seiner Boden- und Brückendeckliste aus, es sei denn, der Typ des Schützen hat `DamageSelf=yes` oder der Gefechtskopf ist `[CombatDamage] CrushWarhead=` (`0x004896DD..0x004896FC`). Phobos `Explosion_Damage_DamageSelf` (`0x004896EC`) überspringt diesen Test zu `0x00489702`, wenn der Sprengkopf Selbstschaden zulässt.
- `BuildingClass::ReceiveDamage` gibt Null für den eigenen Schuss eines Gebäudes bei `0x00442262` zurück. Phobos `BuildingClass_ReceiveDamage_DamageSelf` (`0x0044224F`) überspringt diese Rückkehr zu `0x00442268` für einen zulässigen Sprengkopf.
- Die Luftphase von `DamageArea` im Retail nimmt den Schützen bedingungslos auf. Phobos `MapClass_DamageArea_AirDamageSelfFix` (`0x00489416`) ist eine Fehlerbehebung: Solange Phobos spielt, wird ein Flugzeug nur dann von seiner eigenen Explosion getroffen, wenn sein Typ über `DamageSelf=yes` verfügt oder der Sprengkopf Selbstschaden zulässt. `CrushWarhead=` spielt da keine Rolle. Die Behebung gehört zu Phobos; ein Retail-Spiel oder `[General] Phobos=no` behält daher die native Luftaufnahme.

Quelle: `src/Ext/WarheadType/Hooks.cpp`, `src/Ext/WarheadType/Body.cpp`, `src/Ext/Rules/Body.cpp` (der Schalter, von Starkku) und `src/Misc/Hooks.BugFixes.cpp` (der Luft-Fix, von NetsuNegi).

## Wo VERA20K es besitzt

- `rules/warhead_type.rs`: der Sprengkopf pro Sprengkopf `AllowDamageOnSelf`, gelesen über `phobos_switch::phobos_read`.
- `rules/ruleset/general.rs`: der `[General] AllowDamageOnSelf`-Fallback, über denselben Schalter gelesen.
- `rules/ruleset/country_side.rs`: `RuleSet::allow_damage_on_self_for`, das vom Sprengkopf auf das Globale zurückfällt und bei ausgeschaltetem Phobos-Schalter Nein zurückgibt.
- `sim/combat/combat_aoe.rs`: die Boden-/Deck- und luftgestützten Quellenzulassungen; die Luftkorrektur läuft nur, solange Phobos spielt.
- `sim/combat/receiver_call.rs`: die Selbstrückgabe des Gebäude-Empfangspräludiums.
- `rules/ruleset/config_hash.rs`: der globale und der Pro-Sprengkopf-Wert gehen in den Mehrspieler-Regel-Digest ein.

## Bekannte Einschränkung

`Psychedelic=yes` wirkt weiterhin nicht auf den Schützen (oder Einheiten seiner Seite), auch wenn `AllowDamageOnSelf=yes` die Explosion auf ihn wirken lässt: Die Psychedelic-Stufe schließt Ziele aus, die mit dem Quellhaus verbündet sind – dazu gehört der Schütze selbst.
