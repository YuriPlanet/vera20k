---
layout: default
title: "Phobos-Sprengkopf-Overrides für Jumpjet-Eigenschaften"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos-Sprengkopf-Overrides für Jumpjet-Eigenschaften

Dieses Phobos-Feature ist in jedem VERA20K-Build enthalten, auch im
Release-Build. Eine der folgenden Tasten oder `[General] Phobos=yes` schaltet
den Phobos-Schalter des Spiels ein. Bei ausgeschaltetem Schalter (auch
`[General] Phobos=no`) werden die Tasten ignoriert, und das Ziel behält seinen
eigenen Jumpjet-Block.

Ein Sprengkopf mit `IsLocomotor=yes`, dessen `Locomotor=` auf `Jumpjet` (oder
die GUID `{92612C46-F71F-11D1-AC9F-006008055BB5}`) zeigt, kann die
Jumpjet-Parameter überschreiben, die das Ziel beim Anheben erhält. Dies ist der
Anhebe-Pfad der Magnetron-Klasse.

```ini
[SOMEWARHEAD]                       ; Eintrag in [Warheads]
IsLocomotor=yes
Locomotor=Jumpjet
JumpjetTurnRate=                    ; Ganzzahl, erbt vom Zieltyp
JumpjetSpeed=                       ; Ganzzahl, erbt vom Zieltyp
JumpjetClimb=                       ; Gleitkommazahl, erbt vom Zieltyp
JumpjetCrash=                       ; Gleitkommazahl, erbt vom Zieltyp
JumpjetHeight=                      ; Ganzzahl in Lepton, erbt vom Zieltyp
JumpjetAccel=                       ; Gleitkommazahl, erbt vom Zieltyp
JumpjetWobbles=                     ; Gleitkommazahl, erbt vom Zieltyp
JumpjetNoWobbles=                   ; Wahrheitswert, erbt vom Zieltyp
JumpjetDeviation=                   ; Ganzzahl in Lepton, erbt vom Zieltyp
```

## Auswertung und Priorität

- Jeder Wert ist ein Phobos-`Nullable`: eine fehlende Taste oder ein vom Leser
  abgelehnter Wert behält den vorherigen Wert; `<default>`, `none` oder
  `<none>` löscht das Override, sodass der Jumpjet-Block des Ziel-`[TechnoType]`
  geerbt wird.
- Die Tasten werden pro geordneter Rules-Schicht gelesen und erhalten, wie in
  `WarheadTypeExt::LoadFromINIFile` (`src/Ext/WarheadType/Body.cpp`). Eine
  spätere Schicht, die eine Taste auslässt oder einen ungültigen Wert schreibt,
  löscht einen früher gültig gelesenen Wert nicht.
- `JumpjetTurnRate`, `JumpjetSpeed`, `JumpjetHeight` und `JumpjetDeviation`
  nutzen den Ganzzahlleser; `JumpjetClimb`, `JumpjetCrash`, `JumpjetAccel`
  und `JumpjetWobbles` lesen eine Double-Zahl und speichern das nächste `f32`;
  `JumpjetNoWobbles` nutzt den Wahrheitswertleser.
- Jede Taste schaltet den Phobos-Schalter allein ein.

## Laufzeitwirkung

- Installiert ein `IsLocomotor`-Sprengkopf einen Jumpjet-Locomotor an einem
  Fahrzeug oder Flugzeug, ersetzen die aufgelösten Overrides die passenden
  Felder des Jumpjet-Blocks des Ziels; nicht gesetzte Felder behalten die
  Werte des Zieltyps. Der Hook deckt alle neun Felder ab, auch `NoWobbles`
  und `Deviation` (`src/Ext/Unit/Hooks.Jumpjet.cpp`).
- Ein Magnetron lässt sein Opfer fallen, sobald sich sein Ziel ändert: durch
  ein neues Ziel, Stopp oder den Verlust des Ziels.
- `JumpjetHeight` ist in Lepton angegeben. Ein Wert unterhalb der Zellhöhe
  (208 Lepton) wird beim Verknüpfen der Jumpjet-Flugparameter auf 208
  begrenzt; dieses Override unterliegt derselben Untergrenze.
- Ein Fahrzeug mit `Crashable=yes`, etwa ein gelandeter Night Hawk oder
  Belagerungshubschrauber, das zerstört wird, während ein Magnetron es hält,
  stürzt ab und wird entfernt. Ohne Phobos landet sein Rumpf ohne
  Trefferpunkte und bleibt auf der Karte stehen.
- Das Override wirkt nur, wenn der installierte Locomotor tatsächlich Jumpjet
  ist; andere Locomotor-Arten ignorieren die Jumpjet-Tasten.
- Ein Schwebefahrzeug, das ein Magnetron absetzt, schwebt, wenn es in diesem
  Moment aktiv ist. Ein Roboterpanzer, dessen Roboterkontrollzentrum während
  des Anhebens ausfiel oder zurückkam, behält nicht mehr den vorherigen Zustand.
- Bei ausgeschaltetem Phobos wird das Override geleert, und die gewöhnlichen
  Jumpjet-Werte des Zieltyps gelten.
- Bei eingeschaltetem Phobos beendet ein Fahrzeug, das beim Drehen angehoben
  wird, die Drehung mit `JumpjetTurnRate` (Hook `0x0054AE44`). Nach der Landung
  gilt wieder sein `ROT` (`0x0054DAC4`). Ohne Phobos dreht es durchgehend mit
  `ROT`.

## Zuständigkeit in VERA20K

- `src/rules/jumpjet_params.rs`: `JumpjetOverride` liest die neun Tasten und
  legt gesetzte Werte über einen `JumpjetParams`-Block.
- `src/rules/native_processing/`: `ProcessedType::warhead_jumpjet` erhält die
  Werte über die geordneten Rules-Schichten.
- `src/rules/warhead_type.rs` und `src/rules/ruleset/loading.rs`: projizieren
  das Override und leeren es bei ausgeschaltetem Phobos-Schalter.
- `src/sim/locomotor_lift.rs` und `src/sim/combat/world_receiver.rs`: wenden
  das Override beim Installieren eines Jumpjet-Locomotors an, bevor die
  Flugparameter die Höhenuntergrenze anwenden.
- `src/rules/ruleset/config_hash.rs`:
  `phobos-warhead-jumpjet-override-v1` nimmt nicht-standardmäßige Overrides in
  den Regeldigest auf, solange Phobos eingeschaltet ist.
- Speichermigration: `ProcessedType::warhead_jumpjet` beginnt mit neun nicht
  gesetzten Overrides, sodass ältere Spielstände für jeden Zieltyp dessen
  eigenen Jumpjet-Block erben.