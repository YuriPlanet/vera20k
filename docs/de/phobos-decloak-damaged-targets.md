---
layout: default
title: "Optionale Enttarnung des Phobos-Sprengkopfes"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Enttarnung des Phobos-Sprengkopfes

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Jeder VERA20K-Build enthält diese Phobos-Funktion. Der Phobos-Schalter des Spiels aktiviert sie, wenn die Regeln, der Modus oder die Karte `DecloakDamagedTargets` in `[General]` oder bei einem in `[Warheads]` gelisteten Sprengkopf enthalten oder `[General] Phobos=yes` gesetzt ist. Bei ausgeschaltetem Schalter bleibt gamemds bedingungsloses `StartUncloaking(0)` erhalten.

Bei eingeschaltetem Schalter entscheidet der Sprengkopf, ob ein getarntes Objekt, das er beschädigt, sich zu enttarnen beginnt.

```ini
[General]                     ; rulesmd.ini
DecloakDamagedTargets=true    ; boolean, default yes

[SOMEWARHEAD]                 ; a [Warheads] entry
DecloakDamagedTargets=        ; boolean, defaults to [General]
```

Der Sprengkopfschlüssel ist ein Phobos `Nullable<bool>`: `yes` und `no` überschreiben den globalen, während ein leerer, `none` oder ungültiger Wert ihn bei `[General]` belässt.

## Native Fundstellen

- `TechnoClass::ReceiveDamage @ 0x00701900` ruft virtuelles `+0xFC` (`0x00703850`, `StartUncloaking(0)`) bei `0x0070281D` für jedes Ergebnis auf, das nicht NowDead ist. Wenn Phobos läuft, ersetzt `TechnoClass_ReceiveDamage_Decloak` (`0x00702819`) diesen Aufruf und fährt bei `0x00702823` fort: Nur ein Sprengkopf mit dem Wert „Ja“ enttarnt das Objekt, und ein Sprengkopf ohne Phobos-Erweiterung überspringt es. Bei ausgeschaltetem Schalter bleibt der Retail-Aufruf erhalten, abgesehen vom Ares-Auslassen unberührter Treffer weiter unten.
- Phobos `ShieldClass::ReceiveDamage` enttarnt den Besitzer des Schildes, wenn der Schild einen positiven Treffer erleidet, nachdem seine `ReceivedDamage`-Grenzen feststehen und der Sprengkopf dies zulässt, bevor der native Empfänger läuft. Ein Treffer, den der Schild vollständig absorbiert, enttarnt den Besitzer dennoch; eine Heilung tut das nie. Dieser Pfad läuft nur bei eingeschaltetem Phobos-Schalter.
- Wenn Ares neben Phobos läuft, überspringt Ares‘ Nachspiel bei `0x00702819` die native Enttarnung für einen Treffer, der das Objekt unberührt lässt, sodass ein vollständig absorbierter Treffer den Besitzer nur durch den Schild hindurch zum Vorschein bringt.

Quelle: `src/Ext/Techno/Hooks.ReceiveDamage.cpp`, `src/New/Entity/ShieldClass.cpp`, `src/Ext/WarheadType/Body.cpp` und `src/Ext/Rules/Body.cpp`, von Starkku.

## Wo VERA20K es verankert

- `rules/warhead_type.rs`: `DecloakDamagedTargets` pro Sprengkopf.
- `rules/ruleset/general.rs`: `[General] DecloakDamagedTargets`.
- `rules/ruleset/country_side.rs`: `RuleSet::decloak_damaged_targets_for`, das vom Sprengkopf auf den globalen Wert zurückfällt.
- `sim/shield.rs`: `ShieldReceipt::shield_damage_positive`.
- `sim/combat/world_receiver.rs`: beide Enttarnungsaufrufe über `start_uncloaking_for_damage`; bei ausgeschaltetem Schalter bleibt der native Pfad.
