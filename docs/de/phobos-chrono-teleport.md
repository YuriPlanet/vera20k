---
layout: default
title: "Chronosphäre: Teleport und Bewegung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Chronosphäre: Teleport und Bewegung

Phobos löst die Darstellung und die Verzögerungen der Chronosphäre aus
`[General]` in Einstellungen pro Typ, lässt ein Gebäude wählen, an welchen
Positionen es funkelt, und liest Animationslisten statt eines einzelnen Namens.

```ini
[General]
ChronoSparkleDisplayDelay=24          ; Frames zwischen den Funken
ChronoSparkleBuildingDisplayPositions=occupantslots
ChronoSpherePreDelay=60               ; Frames vor der Versetzung
ChronoSphereDelay=0                   ; zusätzliche Frames danach

[VehicleTypes]
0=HTNK
[HTNK]
ChronoSpherePreDelay=12
ChronoSphereDelay=3
WarpOut=WOUT1,WOUT2                   ; eine wird zufällig gewählt
WarpIn=WIN1
Chronoshift.WarpOut=COUT
Chronoshift.WarpIn=CIN
WarpAway=AWAY
ChronoTrigger=no
ChronoDistanceFactor=10
ChronoMinimumDelay=4
ChronoRangeMinimum=2
```

## Verhalten

`ChronoSparkleDisplayDelay` ersetzt den ursprünglichen 24-Frame-Takt der
Funken bei Einheiten, Infanterie, Flugzeugen und Gebäuden. VERA begrenzt einen
nicht positiven Wert auf ein Frame, sodass jedes Frame gezeichnet wird, statt
durch null zu teilen.

`ChronoSparkleBuildingDisplayPositions` ist eine Kommaliste aus `building`,
`occupants`, `occupantslots` und `all`. `occupantslots` (Standard) zeichnet
einen Funken pro `MaxNumberOccupants`-Slot, `occupants` die aktuelle
Besatzungszahl, `building` zusätzlich die Gebäudemitte, `all` alles. Ein
unbekanntes Wort verwirft den ganzen Wert und behält den vorigen. Ein Gebäude
ohne Besatzung funkelt weiter in seiner Mitte. Ohne Phobos gilt die
ursprüngliche Regel: jeder Slot, wenn der Typ Besatzung hat, sonst das Gebäude.

`MuzzleFlashX` wird bis Index 63 gelesen, damit belegte Gebäude Slots über den
ursprünglichen zehn nutzen können. Ein `MaxNumberOccupants` über 64 behält die
ersten 64 Slots.

`ChronoSpherePreDelay` ersetzt den ursprünglichen 60-Frame-Timer in Zustand 0
(`0x7197E4`). `ChronoSphereDelay` ist eine zusätzliche Sperre nach dem Ende der
Zustandsmaschine (`0x719BD9`), die vor der KI des Objekts einmal pro Frame
herunterzählt. Ein Typenschlüssel überschreibt den globalen Wert; ohne Phobos
gelten 60 und 0. Nur eine Chronosphären-Superwaffe nimmt diese Sperre, eine
Verstärkung nicht; der neue Wert ist `max(Rest, Einstellung)`, damit eine
laufende Verzögerung nie verkürzt wird.

Die Warp-Animationsschlüssel sind Listen. `WarpOut` gilt für die Abfahrt eines
gewöhnlichen Teleports, `WarpIn` für die Ankunft,
`Chronoshift.WarpOut`/`.WarpIn` überschreiben sie bei einer
Chronosphären-Superwaffe, `WarpAway` ersetzt Ares' Kriegskopf-Animation bei
einer temporalen Löschung. Eine nicht leere Liste liefert einen Eintrag; bei
einem Eintrag sind die Grenzen gleich, es wird keine Zufallszahl verbraucht.
Eine leere Liste fällt ohne Zufall auf die globale
Animation zurück, ein Name ohne `[Animations]`-Eintrag wird dagegen vor der Zufallswahl aus der Liste entfernt, wie bei Phobos' `AnimTypeClass::Find`. Mit Phobos nutzt eine Ankunft ohne Typenliste
`[General] WarpIn=`, ohne Phobos bleibt es bei `WarpOut=`.

`ChronoTrigger`, `ChronoDistanceFactor`, `ChronoMinimumDelay`,
`ChronoRangeMinimum` und `ChronoDelay` überschreiben diese `[General]`-Schlüssel
pro Typ für Teleport-Bewegung und werden nur mit Phobos gelesen.

## Native Stellen

- `TeleportLocomotionClass::Process @ 0x007192F0`: Timer in Zustand 0
  (`0x7197E4`, ECX `0x3C`), `ChronoDelay`-Schreiben in Zustand 3
  (`0x719973`), Ankunftsanimation in Zustand 5 (`0x719B1E`) und Warp-Latch in
  Zustand 7 (`0x719BD9`).
- `0x7193F6`/`0x719742` sind die gewöhnlichen `WarpOut`/`WarpIn`-Stellen,
  `0x719827`/`0x719B1E` die Chronoshift-Varianten, `0x71A8BD` ist WarpAway.
- Gebäudefunken `0x4403D4..0x44055D` (Slot-Schleife, `MuzzleFlash`-Lookup und
  Mittelpunkt); Funken-Takt für Einheit/Infanterie/Flugzeug `0x736234`,
  `0x51BAFB`, `0x414C0B`.
- Phobos `src/Ext/Building/Hooks.cpp` implementiert die Positionsflags;
  `src/Ext/TechnoType/Hooks.Teleport.cpp` die Verzögerungs-Hooks.

## Zuständigkeit in VERA20K

- `src/rules/ruleset/general.rs` — die vier `[General]`-Schlüssel und der
  Enum-Parser.
- `src/rules/object_type.rs`, `src/rules/object_type/reader.rs` — die
  Typenüberschreibungen und Animationslisten.
- `src/rules/object_type/queries.rs` — `chrono_*` und `warp_*_anims`, jeweils
  durch `rules.phobos()` geschützt.
- `src/rules/art_data.rs` — `MuzzleFlash0..63`.
- `src/sim/temporal.rs` — `sparkle_period`, Einheiten-/Gebäudefunken, WarpAway.
- `src/sim/movement/teleport_movement.rs` — `ChronoDelay`,
  `teleport_warp_anim`.
- `src/sim/movement/teleport_chrono.rs` — Vor-/Nachverzögerung und typisiertes
  `ChronoDelay`.
- `src/sim/game_entity.rs` — der Slot `seldom.warp_in_extra_delay`; sein
  Owner-Typ `WarpInExtraDelay` steht in `src/sim/movement/teleport_state.rs`.
- `src/rules/ruleset/config_hash.rs` — `phobos-chrono-teleport-v1` deckt alle
  diese Eingaben ab.
- `src/sim/snapshot/migration.rs`, `src/sim/snapshot/early_columns.rs` — die
  Migration `PHOBOS_CHRONO_TELEPORT` (`0xCC1705D7`) füllt den Zähler der
  Einfrierverzögerung für jeden älteren Schreiber mit Null, so wie diese
  Partien fortgesetzt wurden.

Regressionstests: `phobos_type_chrono_keys_override_general`,
`phobos_warp_animation_lists_and_chrono_sparkle_positions`,
`phobos_type_warp_anim_lists_drive_both_ends_of_a_relocation`,
`phobos_extra_warp_in_delay_freezes_then_releases`,
`nonpositive_chrono_sparkle_delay_is_one_frame`,
`muzzle_flash_positions_read_past_the_stock_ten_slots` und der eingefrorene
Spielstand `phobos-chrono-teleport.sav`.

## Kompatibilitätshinweise

- Zustand 5 baut nach der Ankunftsanimation noch eine eigene `WarpOut`-
  Animation (`0x719B7C`); VERA zeichnet weiterhin eine Animation pro Abfahrt
  oder Ankunft.
- `MuzzleFlashX` über 63 wird ignoriert. Kein Retail- oder
  Phobos-dokumentierter Typ setzt ein so hohes `MaxNumberOccupants`.
- Der Gebäudemittelfunken nutzt immer die Foundation-Mitte; Phobos'
  `GetCenterCoords`-Virtual ist nicht anderweitig portiert.
- `ChronoSphereDelay` friert die KI über `ai_frozen` ein, blockiert
  Schadensabsorption/-immunität über `is_warping_out` und macht das Objekt im
  gemeinsamen Feuerfehler-Welt-Gate unzielbar/feuerunfähig; Leser außerhalb
  dieser Pfade sehen weiterhin nur den originalen `is_warped_out`-Status.
