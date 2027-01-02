---
layout: default
title: "Erweiterte Gattling-Rate-Down-Logik"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Erweiterte Gattling-Rate-Down-Logik

Ein `IsGattling=yes`-Typ senkt seinen Gattling-Wert beim Abbau normalerweise ohne
Verzögerung, ohne Zielwechsel-Reset und ohne Munitions-Übersteuerung um
`RateDown`. Diese vier TechnoType-Schlüssel passen diesen Abbau an.

```ini
[SOMETYPE]                         ; TechnoType, rulesmd.ini
RateDown.Delay=0                   ; Ganzzahl in Spielbildern, Standard 0
RateDown.Reset=no                  ; Wahrheitswert, Standard no
RateDown.Cover.Value=0             ; Gattling-RateDown-Wert, Standard 0
RateDown.Cover.AmmoBelow=-2        ; Munitionsschwelle, Standard -2
```

- `RateDown.Delay` hält den Gattling-Wert nach dem Feuern so viele Spielbilder
  zurück. Jeder Abbauaufruf sammelt seine Tick-Zahl; der erste Abbau nach dem
  Aufladen wartet die Verzögerung ab, spätere Abbaue laufen sofort weiter. Ein
  negativer Wert überspringt in beiden Abbau-Hooks die Wertschreibung, während
  die native Stufenprüfung weiterhin bei jedem Aufruf läuft.
- `RateDown.Reset=yes` setzt Gattling-Wert, Stufe und Verzögerungsakkumulator
  zurück, wenn ein Ziel gesetzt, gewechselt oder verloren wird. Dasselbe Ziel
  erneut zu setzen setzt nicht zurück. War die alte Stufe ungleich 0, läuft der
  native `GattlingRateDown(0)`-Pfad, der die Report-Schleife freigibt und die
  Verzögerungsbuchhaltung des Hooks anwendet.
- `RateDown.Cover.Value` ersetzt `RateDown`, solange die aktuelle Munition des
  Typs kleiner oder gleich `RateDown.Cover.AmmoBelow` ist
  (`Ammo <= Schwelle`). Ein Cover-Wert von 0 setzt den Gattling-Wert auf null.
  Unbegrenzte Munition ist `-1`; mit dem Standard `-2` bleibt daher die
  ursprüngliche Rate für munitionslose Typen erhalten.
- Das Aufladen eines Gattling-Typs leert den Verzögerungsakkumulator und das
  Flag für den ersten Abbau, wie es der native Ladehook tut. Die zuletzt
  zurückgesetzte Ziel-ID bleibt erhalten.

Die Schlüssel sind TechnoType-Regelschlüssel. Jeder einzelne wählt Phobos, wenn
der Erweiterungsschalter auf Auto steht; `[General] Phobos=no` behält den
ursprünglichen Abbau und ignoriert die Laufzeitwerte. Nicht-Standardwerte gehen
in den Mehrspieler-Regelskürzel ein.

## Native Stellen

- `TechnoTypeExt` liest die vier Schlüssel mit den Standards `0`, `false`, `0`,
  `-2` (`src/Ext/TechnoType/Body.cpp`). `TechnoExt` initialisiert
  `AccumulatedGattlingValue = 0`, `ShouldUpdateGattlingValue = false` und
  `LastTargetID = 0xFFFFFFFF` (`src/Ext/Techno/Body.h`).
- `TechnoClass_GattlingValueRateDown_GattlingRateDownDelay` (`0x70DE40`,
  `src/Ext/Techno/Hooks.Misc.cpp`) hakt sich in das `DecreaseValue` des
  Gebäudeleerlaufs ein: Es addiert einen Tick, wartet `RateDown.Delay` bis zum
  ersten Abbau ab, leert den Akkumulator nach Ablauf der Verzögerung, wählt bei
  wenig Munition `Cover.Value` und zieht `rateDown * verbleibende Ticks` ab.
- `TechnoClass_GattlingRateDown_GattlingRateDownDelay` (`0x70E01E`) hakt sich in
  `UpdateGattlingStage` ein: Es summiert die Tick-Zahl des Aufrufs, setzt den
  Wert bei `ticks == 0` oder Rate 0 auf null und wendet sonst dieselbe Formel
  mit Verzögerung und Cover an. Die native Stufenprüfung folgt weiterhin.
- `TechnoClass_GattlingRateUp_GattlingRateDownReset` (`0x70DE70`) leert bei
  jedem Aufladen den Verzögerungsakkumulator und das Flag.
- `TechnoExt::UpdateGattlingRateDownReset`
  (`src/Ext/Techno/Body.Update.cpp:633-654`) läuft von `SetTarget`
  (`0x6FCF3E`) und den direkten Zielschreibungen beim Angriffslauf
  (`0x4DF3D3`, `0x4DF46A`, `0x4DF4A5`) in `src/Ext/Techno/Hooks.cpp`. Es setzt
  bei fehlendem oder geändertem Ziel zurück und ruft `GattlingRateDown(0)` auf,
  wenn die alte Stufe ungleich 0 war.
- VERA liest die Schlüssel in `src/rules/phobos_rate_down.rs` über
  `rules/object_type/reader.rs` in `ObjectType::phobos_rate_down`.
  `GattlingState` speichert Akkumulator, Flag und letzte Ziel-ID;
  `src/sim/combat/gattling.rs` und
  `src/sim/world/techno_ai/building_missions.rs` verwenden die Phobos-Pfade nur
  bei aktivem `RuleSet::phobos()`. Ziel-Resets laufen im dargestellten
  Zielsetzer (einschließlich seiner Bare-Storage-Aufrufer: Fallschirm-, Temporal-,
  Parasiten-, Abtrenn-, Drainer- und Superwaffen-Zielschreibungen) und in beiden
  direkten Zielschreibungen des Angriffslaufs (`0x4DF3D3`, `0x4DF46A`,
  `0x4DF4A5`).
  `rules/ruleset/config_hash/later_parts.rs` nimmt Nicht-Standardwerte in das
  Mehrspieler-Kürzel auf; die Snapshot-Historie ergänzt alte Spielstände mit
  Akkumulator 0, Flag false und Ziel-ID `0xFFFFFFFF`. Boden-`Cell`-Ziele haben
  in VERA keine AbstractClass-`UniqueID` und verwenden deshalb einen
  Zellschlüssel mit gesetztem Bit 31 (der aufgelöste Index einer echten Zelle
  oder ein gemeinsamer Dummy-Zellschlüssel). Dieselbe Zelle setzt daher nicht
  erneut zurück, eine andere Zelle oder ein Zielverlust schon.

## Abweichungen

- Der Spielstand speichert die letzte Ziel-ID bei Objektzielen als VERAs stabile
  native eindeutige ID (bei Boden-`Cell`-Zielen als markierten Zellschlüssel);
  alte Spielstände beginnen bei `0xFFFFFFFF`, sodass die erste
  `RateDown.Reset`-Zielsetzung nach dem Laden wie bei einem frischen nativen
  Objekt zurücksetzt.