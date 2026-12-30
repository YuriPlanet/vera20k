---
layout: default
title: "Phobos Erntefahrzeug-Steuerung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos Erntefahrzeug-Steuerung

Diese Schlüssel lassen ein Erntefahrzeug Wache halten, in Portionen entladen,
eigene Ernte- und Entladeraten nutzen und nach dem Entladen zum nächsten
Erzfeld fahren:

```ini
[General]
HarvesterDumpAmount=0.0        ; Float, <= 0 entlädt den ganzen Slot
HarvesterScanAfterUnload=false ; Boolean
Storage.TiberiumIndex=-1       ; Integer, -1 behält die Erzart, braucht Ares

[VehicleTypes]
0=HARV
[HARV]
Harvester=yes
Harvester.CanGuardArea=false              ; Boolean
Harvester.CanGuardArea.RequireTarget=false
HarvesterScanAfterUnload=yes             ; Boolean, optional
HarvesterLoadRate=5                      ; Integer, optional
HarvesterDumpRate=0.01                   ; Minuten, optional
HarvesterDumpAmount=3                    ; Float, optional
```

`Harvester.CanGuardArea=` lässt ein Erntefahrzeug den Mission Area Guard
annehmen, statt auf Harvest umgeschaltet zu werden. Nur ein von einem
Menschen gesteuertes Erntefahrzeug liest den Schlüssel, damit KI-Ernter
weiterarbeiten. Mit `Harvester.CanGuardArea.RequireTarget=` braucht der
Wacheinsatz ein Ziel in der Area-Guard-Reichweite des Typs; ohne eines wird
wieder Harvest eingereiht.

`HarvesterDumpAmount=` begrenzt, wie viel ein Entladevorgang abgibt, wie in
Tiberian Sun; `0` oder weniger entlädt den ganzen Slot. Am Typ überschreibt es
das globale `[General] HarvesterDumpAmount=`.

`HarvesterDumpRate=` ist die Zeit für eine Portion der Entladeanimation in
Minuten, `HarvesterLoadRate=` die Stage-Rate des Erntetakts. Beide erben
`[General] HarvesterDumpRate=` / `[General] HarvesterLoadRate=`, wenn der Typ
sie nicht schreibt.

`HarvesterScanAfterUnload=` lässt ein leeres Erntefahrzeug nach dem Entladen
seinen Long-Scan-Bereich neu absuchen und zu einem näheren Erzfeld fahren,
statt zu der beim Vollwerden gemerkten Zelle. Ein `Weeder=`-Ernter behält den
ursprünglichen Rückweg. Der Schlüssel ist optional und erbt den
`[General]`-Wert.

Eingeschaltet kann ein frisch gebautes Erntefahrzeug seinen Sammelpunkt der
Waffenfabrik ignorieren, weil der Scan nach dem Entladen das Ziel der Mission
neu bestimmt.

## Wartezelle an der Raffinerie

Ein voller Sammler, der zu weit von seiner Raffinerie entfernt ist oder dessen
Raffinerie besetzt ist, fährt zuerst zu einer Zelle nahe ihrer
`QueueingCell=`. Das Original sucht eine Zelle für ein Räderfahrzeug, in
irgendeinem Teil der Karte. So kann es eine Zelle wählen, die der Sammler
nicht erreicht, oder eine übergehen, die er durch Überrollen befahren könnte.
Mit Phobos sucht ein Sammler ohne `Teleporter=yes` mit seinem eigenen
`SpeedType=` und `MovementZone=` innerhalb des für ihn erreichbaren Gebiets
(`UnitClass_Mission_Harvest_PathfindingFix`, Hook `0x73ED66`).

## Gespeicherte Tiberiumart

`Storage.TiberiumIndex=` lässt die Rohladung eines Fahrzeugs an einem Gebäude
mit `Refinery.UseStorage=yes` einen gewählten Tiberium-Slot füllen statt den
geernteten; `-1`, der Standard, behält die geerntete Art. Der Schlüssel
braucht Ares und ist wirkungslos, solange Phobos aus ist
(`[General] Phobos=no` oder die Phobos-Einstellung des Launchers); dann läuft
der sonst aktive Entladepfad (mit Ares der Ares-Pfad, sonst der originale).

Phobos rechnet nach Wert um,
`Menge * geernteter.Value / gespeicherter.Value`, rundet jeden Float-Schritt
auf binary32, speichert das Ergebnis mit `HouseClass::GiveTiberium` und setzt
die Rohmenge auf null. Aus 10 Ballen einer 25-Wert-Art werden so 5 Einheiten
einer 50-Wert-Art. Die Rohladung wird nicht bar ausgezahlt, wenn der Besitzer
Ressourcen speichert; ein KI-Haus, das Ares in Credits bezahlt, erhält den
umgerechneten Wert. Ein Purifier-Bonus wird weiterhin bar ausgezahlt.

VERA lehnt einen Index außerhalb der vier Speicher-Slots oder der geladenen
Tiberiumarten sowie eine Quelle oder ein Ziel mit Wert 0 ab und behält den
ursprünglichen Slot, statt durch null zu teilen oder die Ladung zu verlieren.
Wie der Phobos-Hook gilt die Umleitung für die Entladung eines Fahrzeugs,
nicht für die Abgabe eines Sklavenfahrzeugs an seinen Besitzer. Auch die
Entladung eines `Weeder=`-Fahrzeugs wird am selben Hook vor seinem
Unkraut-Zweig umgeleitet; sie speichert die gewählte Art und fügt kein
Unkraut hinzu.

## Quelle

- `UnitTypeExt` (`src/Ext/UnitType/Body.h`, `Body.cpp`) liest die sechs Schlüssel.
- `FootClass_MissionAreaGuard_Miner` (`0x4D6D34`, Sprung nach `0x4D6D69`).
- Hooks der Erntegeschwindigkeit in `UnitClass_Harvesting` / `UnitClass_Harvest`
  (`0x73D515`, `0x73D5D5`, `0x73E951`).
- `UnitClass_Mission_Unload_DumpAmount` (`0x73E411`) und der Entladeraten-Hook
  (`0x73E361`).
- `UnitClass_MissionHarvest_HarvesterScanAfterUnload` (`0x73E730`).
- `RulesExt::Storage_TiberiumIndex` (`src/Ext/Rules/Body.cpp`),
  `UnitClass_Unload_Storage`-Hook (`0x0073E474`) und
  `BuildingExt::StoreTiberium`.

## Wo VERA20K es besitzt

- `src/rules/object_type/reader.rs` und `src/rules/object_type.rs` lesen die
  sechs Schlüssel mit den Phobos-Readern; `src/rules/ruleset/general.rs` liest
  die globalen Werte.
- `src/sim/world/techno_ai/mission_handlers.rs` lässt ein passendes
  Erntefahrzeug auf dem gewöhnlichen Area-Guard-Pfad.
- `src/sim/miner/miner_system.rs` setzt die Stage auf die Erntegeschwindigkeit
  des Typs und führt nach dem Entladen den Long-Scan aus.
- `src/sim/miner/refinery_dock.rs` nutzt das Entladetor und die Abgabegrenze des
  Typs und ruft für die Entladung eines Fahrzeugs
  `src/sim/ares_tiberium_storage.rs::phobos_store_tiberium` auf.

## Restpunkte

- VERA hält ganze Ballen, wo native Speichermengen Floats sind; ein positiver
  `HarvesterDumpAmount=` unter 1 entlädt daher einen ganzen Ballen pro Vorgang.
- `Harvester.CanGuardArea.RequireTarget=` nutzt den passiven Greatest-Threat-Scan
  mit Area-Guard-Maske, aber ohne die aufruf-lokalen Sichtlinien- und
  Nebeleingaben von `Target_And_Estimate_Damage`.
- `DefaultToGuardArea=` und `Anim.ShouldUseCellDrawer=` aus demselben
  Phobos-Abschnitt sind nicht portiert.
- VERA lehnt einen außerhalb des Bereichs liegenden `Storage.TiberiumIndex=`
  oder eine Quelle bzw. ein Ziel mit Wert 0 ab und behält den ursprünglichen
  Slot; Phobos prüft diese Werte nicht.
