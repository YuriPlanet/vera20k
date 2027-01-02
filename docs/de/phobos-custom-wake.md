---
layout: default
title: "Benutzerdefinierte Wasserwachen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Benutzerdefinierte Wasserwachen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Jeder Build enthält diese Phobos-Funktion; sie wird über den Phobos-Schalter
aktiviert. Sie wählt die Animation, die eine fahrende Einheit auf dem Wasser
hinterlässt, und gibt einem Einheitentyp eine eigene Animation für die
Bewegungswache, das Parasiten-Grapple und das Sinken.

```ini
[General]                         ; rulesmd.ini
Wake.Grapple=                     ; AnimationType, Standard: Wake des Typs
Wake.Sinking=                     ; AnimationType, Standard: Wake des Typs

[AudioVisual]                     ; rulesmd.ini
WalkLocomotorMakesWake=false      ; Boolean, Standard nein
HoverLocomotorMakesWake=true      ; Boolean, Standard ja
DriveLocomotorMakesWake=true      ; Boolean, Standard ja
ShipLocomotorMakesWake=true       ; Boolean, Standard ja

[TechnoType]                      ; für die Bewegungswache ein [VehicleTypes]-
                                  ; oder [InfantryTypes]-Eintrag; Parasitenopfer
                                  ; kann jeder TechnoType sein
MakesWake=                        ; Boolean, Standard: Schalter des aktuellen
                                  ; Fortbewegungstyps
Wake=                             ; AnimationType, Standard [General] Wake
Wake.Grapple=                     ; AnimationType, Standard [General]
                                  ; Wake.Grapple, dann Wake des Typs
Wake.Sinking=                     ; AnimationType, Standard [General]
                                  ; Wake.Sinking, dann Wake des Typs
```

`MakesWake` ist ein Phobos-`Nullable<bool>`: Fehlt der Wert, ist er leer oder
ungültig, gilt der `[AudioVisual]`-Schalter für den aktuell verwendeten
Fortbewegungstyp; `yes` erzeugt bei allen vier unterstützten Typen eine Wache,
`no` unterdrückt sie auch bei eingeschaltetem globalen Schalter. Die drei
Animationsschlüssel sind `Nullable`-Animationsnamen: `<default>`, `none` und
`<none>` leeren diese Ebene und lassen die nächste greifen; ein leerer Wert
behält die vorherige Ebene.

Bewegungswachen entstehen nur für Unit- und Infantry-Objekte. Ein Aircraft
hinterlässt keine Bewegungswache; sein `Wake.Grapple` wird aber gelesen, wenn es
Opfer eines Parasiten-Grapples ist. `Wake.Sinking` gilt für Unit-Rümpfe; ein
sinkendes Aircraft behält `[General] Wake`.

Die Ketten lauten:

- Bewegung: `[TechnoType] Wake` → `[General] Wake`;
- Grapple: `[TechnoType] Wake.Grapple` → `[General] Wake.Grapple` →
  `[TechnoType] Wake` → `[General] Wake`;
- Sinken: `[TechnoType] Wake.Sinking` → `[General] Wake.Sinking` →
  `[TechnoType] Wake` → `[General] Wake`.

Das Lesen eines dieser Schlüssel ist eine Phobos-Eingabe und schaltet Phobos
für dieses Spiel ein. `[General] Phobos=no` hält alle Funktionen aus, auch wenn
die Abschnitte die Schlüssel enthalten; die Starteinstellung ist die äußere
Antwort. Ein Spielstand, ein Replay und jeder Spieler eines Onlinespiels
tragen dieselben geparsten Werte mit den Regeln.

## Originalverhalten

Ohne Phobos hinterlassen `Drive`, `Hover` und `Ship` weiterhin
`[General] Wake`; `Walk` hinterlässt keine. Ein `Ship` mit `Underwater=yes`
hinterlässt keine, ebenso wenig eine Einheit auf einer Brücke, eine nicht
bewegte Einheit oder ein `Hover` in einem Tube. Parasiten-Grapple und ein
sinkender Rumpf verwenden `[General] Wake`. Die neuen globalen Schlüssel
`Wake.Grapple` und `Wake.Sinking` werden ignoriert.

Mit Phobos werden die vier `[AudioVisual]`-Schalter mit den oben genannten
Standardwerten gelesen. Originaldaten behalten daher die bisherigen
Drive/Hover/Ship-Wachen und erhalten keine Walk-Wache. Die Typschlüssel
überschreiben nur, was der aktuelle Fortbewegungstyp sonst täte.

In Yuris Rache 1.001 kann ein Riesenkrake auch ein Ziel ohne `Naval=yes`
auf dem Wasser packen. Dabei erscheint die Originalgrafik `SQDG` in den
Spielerfarben des Kraken. Die richtungsabhängigen Feueranimationen wie
`SQDG_N` enden, sobald der Krake zum Angriff abtaucht. `Wake.Grapple`
ändert die Wellen um das Ziel.

## Native Stellen

- Drive: `0x4B079D` liest `MakesWake`, `0x4B0828` ist der No-Wake-Zweig,
  `0x4B0814` liest die Wachenanimation.
- Hover: `0x514A32`, No-Wake `0x514AC8`, Animation `0x514AB4`.
- Ship: `0x69FE4A`, No-Wake `0x69FEF0`, Animation `0x69FEDC`.
- Walk: `WalkLocomotionClass_Process_Wake` bei `0x75AC93`; der Hook prüft
  `Is_Really_Moving_Now` (`0x0075CB20`), `CurrentFrame % 10 == 0`, die
  Brückenflagge und den Landtyp Water, bevor er die Wache erzeugt.
- Parasit: Der Opferzeiger wird bei `0x629E9B` gesichert, die Animation bei
  `0x629FA3` gewählt, und der Hook kehrt bei `0x629FA9` zurück.
- Sinken: `0x7365AD` (Unit AI) und `0x737F05` (ReceiveDamage), Rückkehr bei
  `0x7365B3` und `0x737F0B`.

Quelle: `src/Ext/Techno/Hooks.Misc.cpp`, `src/Ext/TechnoType/Body.cpp` und
`src/Ext/Rules/Body.cpp` (von Noble Fish).

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs`: `[General] Wake.Grapple` und `Wake.Sinking`
  sowie die vier `[AudioVisual]`-Schalter, gelesen über
  `phobos_switch::phobos_read`.
- `rules/object_type.rs` und `rules/object_type/reader.rs`: `MakesWake`,
  `Wake`, `Wake.Grapple` und `Wake.Sinking` eines TechnoType als nullable
  Überschreibungen.
- `rules/object_type/queries.rs`: `makes_wake` wählt die Antwort des aktiven
  Fortbewegungstyps; `wake_name`, `grapple_wake_name` und
  `sinking_wake_name` gehen die Fallback-Ketten entlang.
- `sim/world/mod.rs`: `wake_anchor_for` behält die nativen Takt- und
  Wasserprüfungen und liefert den Animationsnamen des Typs; Walk verwendet
  `is_really_moving_now`, die anderen drei `is_moving_now`.
- `sim/world/sim_frame_upkeep.rs`: `spawn_wakes_for_frame` löst für jeden
  Rumpf den Typ auf und internt dessen eigenen Animationsnamen.
- `sim/combat/parasite_grapple.rs`: `grapple_wakes` verwendet die
  `Wake.Grapple`-Kette des Opfers.
- `sim/world/sinking.rs`: `tick_ship_sinking` verwendet die
  `Wake.Sinking`-Kette des sinkenden Rumpfs.
- `rules/effect_asset_catalog.rs`: bindet die globalen und typspezifischen
  Wachennamen an ART, auch wenn kein anderer Erzeuger sie nennt.
- `rules/ruleset/config_hash.rs`: Die globalen Schalter und die vom Typ
  gesetzten Werte gehen in den Mehrspieler-Regelhash ein, solange Phobos
  läuft.

## Kompatibilitätshinweise

- Nur Drive, Hover, Ship und Walk haben einen Phobos-Wachen-Hook. Ein Typ mit
  Mech-, Fly-, Jumpjet-, Rocket-, Teleport- oder Tunnel-Locomotor erzeugt auch
  mit `MakesWake=yes` keine Bewegungswache; `makes_wake` antwortet für diese
  Typen mit false.
- Der Walk-Takt ist `% 10 == 0` der Binärframe, entsprechend der Frame-Prüfung
  des nativen Walk-Hooks. Drive und Hover verwenden `% 10`, Ship `% 8`.
- Andere originale Nutzer von `[General] Wake` (ein ins Wasser fallendes
  Trümmerstück, ein Meteoreinschlag und ähnliche Effekte) behalten diese
  Animation. `Wake.Grapple` und `Wake.Sinking` betreffen nur die von Phobos
  gehackten Pfade Parasitenopfer und Schiffsinken.
- `Wake.Sinking` gilt für Unit-Rümpfe. Ein sinkendes Aircraft behält
  `[General] Wake`: Die nativen Hooks dieser Funktion sind die UnitClass-Stellen
  `0x7365AD` und `0x737F05`, während das Aircraft-Sink-Suffix bei `0x414DB6`
  außerhalb davon liegt.
- Ein `Hover`-Fahrzeug, das in einen Tube fährt, erzeugt davor keine Wachen
  mehr; die übrige Tube-Kurve unterdrückt die Animation bereits.
