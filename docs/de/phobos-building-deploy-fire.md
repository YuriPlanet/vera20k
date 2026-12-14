---
layout: default
title: "Optionales Phobos-DeployFire für Gebäude"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales Phobos-DeployFire für Gebäude

Die Original-Schlüssel `DeployFire=` und `DeployFireWeapon=` liegen am
Techno-Typ, aber nur der Deploy-Zweig von `Mission_Unload` einer Einheit liest
sie; das `Unload` eines Gebäudes tat das nie. Phobos lässt ein Gebäude ohne
Factory per Selbstklick oder Deploy-Befehl in `Unload` wechseln und seine Waffe
auf die eigene Zelle abfeuern. Das Wiederholungsintervall setzt
`DeployFireDelay=`:

```ini
[GAPOWR]                      ; rulesmd.ini, BuildingType
DeployFire=yes                ; Boolean, Original-Schlüssel; Phobos liest ihn am Gebäude
DeployFireWeapon=0            ; Waffenslot; Original-Standard 1, -1 bedeutet SelectWeapon
DeployFireDelay=14            ; ganzzahlige Frames; ohne Wert RandomRanged(0, 2)+14
```

Beim Selbstklick (`BuildingClass_ObjectClickedAction_DeployFire`, Hook
`0x443459`) behält Phobos zuerst den Factory-Zweig: Eine nicht primäre Factory
sendet das `Primary`-Ereignis; nur ein leeres `Factory` mit `DeployFire=`
ruft `ClickedMission(Unload)`. In `Mission_Unload` läuft Hook `0x44E371`
(`BuildingClass_Mission_Unload_DeployFire`) nach den Original-Zweigen für
Factory, Passagiere und GapGenerator:

1. Bei `!GapGenerator && DeployFire` wird das Ziel die eigene
   `GetCell()` des Gebäudes;
2. `DeployFireWeapon >= 0` wählt diesen Slot, sonst `SelectWeapon(eigene Zelle)`;
3. Antwortet `GetFireError(cell, weapon, true)` mit `ILLEGAL`, folgt
   `ForceMission(Guard)`, damit das Gebäude nicht dauerhaft in Unload bleibt;
4. `OK` und ein erfolgreiches `Fire` mit einer `FireOnce=`-Waffe führen
   ebenfalls zu `ForceMission(Guard)` (das Unload eines Turret-Gebäudes lässt
   sich nicht zuverlässig abbrechen);
5. Jede andere Antwort gibt `DeployFireDelay` (ohne Wert:
   `ScenarioClass::Random.RandomRanged(0, 2) + 14`) an das Dispatch-Epilog
   zurück, als Intervall bis zum nächsten Frame; das `SkipGameCode` des Hooks
   (`0x44E37F`) ist das Funktionsende, sodass das originale
   `Queue_Mission(Guard)` übersprungen wird und die Mission `Unload` bleibt.

Der Hook `0x730B09` in `DeployCommandClass_Execute` erlaubt außerdem der
Deploy-Taste, das ausgewählte Gebäude nach `Unload` zu schicken; er verlangt ein
online befindliches Gebäude des aktuellen Spielers und schließt Factory und
GapGenerator aus. Selbstklick und Deploy-Taste enden in derselben
`Unload`-Mission.

`DeployFireDelay` ist ein Schlüssel von Phobos' `BuildingTypeExt`; allein
geschrieben wählt er Phobos für diese Partie. Das originale `DeployFire=yes`
allein öffnet Phobos nicht. Setze zusätzlich `DeployFireDelay` oder
`[General] Phobos=yes`. `[General] Phobos=no` schaltet die Funktion ab.

## Wo VERA20K dies hält

- `rules/object_type` — das nur für Gebäude gelesene `DeployFireDelay`
  (`Nullable<int>` über `phobos_read`) und
  `building_deploy_fire_admitted()` mit Ausschluss von Factory und GapGenerator.
- `app/input/context_order/self_click.rs` — der Selbstklick liefert den
  Deploy-Befehl; der Hover-Cursor nutzt dieselbe Selbstklick-Antwort.
- `sim/world/world_commands.rs` — `DeployMcv` schickt ein Structure nach
  `Unload`.
- `sim/world/techno_ai/building_missions.rs` — der DeployFire-Zweig von
  `Mission_Unload`, `GetFireError`/`Fire`/`FireOnce` und die
  `ForceMission(Guard)`-Ausgänge.
- `sim/scenario_tests/world/techno_ai/building_missions_tests.rs` — Szenariotests
  für Schuss, `DeployFireDelay`-Wiederholung, `ILLEGAL`/`FireOnce`-Guard und
  Originalverhalten bei `Phobos=no`.

## Restabweichungen

- Ein Gebäude mit tatsächlich geladenen Passagieren nimmt weiterhin zuerst den
  Original-Entladezweig; eine leere `Passengers=`-Kapazität blockiert DeployFire
  nicht. Die bestehende `UnitAbsorb=`-Lücke bleibt: Nur `InfantryAbsorb=`
  führt seinen Absorber-Scan aus.
- Die eigene Zelle des Gebäudes wird direkt aus seiner `Location` umgerechnet
  (`packed_map_cell`), anders als `own_map_cell` des Einheitenzweigs, der einen
  Locomotor braucht; ein Gebäude hat keinen Foot-Locomotor.
- `DeployFireWeapon=-1` erreicht die vollständige `SelectWeapon`-Auswahl nur mit
  echten Waffen-/Zielkombinationen; Regeltests decken das Lesen ab, der
  Szenariotest verwendet explizit Slot 0.
