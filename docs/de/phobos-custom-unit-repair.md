---
layout: default
title: "Reparaturgebäude anpassen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Reparaturgebäude anpassen

Phobos lässt einen BuildingType den Service von `UnitRepair=`-,
`UnitReload=`-, `Hospital=`- und `Armory=`-Gebäuden abstimmen: wie oft eine
Einheit bedient wird und wie viel jeder bezahlte Tick heilt und kostet.

```ini
[BuildingType]                    ; rulesmd.ini oder Typdaten der Karte
Units.RepairRate=0.02             ; Spielminuten, optional
Units.RepairStep=40               ; Stärke pro Tick, optional
Units.RepairPercent=2.0           ; Kostenfaktor, optional
Units.UseRepairCost=yes           ; no macht den Service kostenlos, optional
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `Units.RepairRate` | Bestandstarif | Serviceperiode; `UnitReload` nutzt `[General] ReloadRate`, `UnitRepair` `URepairRate`, `Hospital`/`Armory` `IRepairRate` |
| `Units.RepairStep` | Bestandsschritt | Stärke pro bezahltem Tick; Infanterie `IRepairStep`, andere `RepairStep` |
| `Units.RepairPercent` | `[General] RepairPercent` | Faktor der Reparaturkosten |
| `Units.UseRepairCost` | Infanterie nein, andere ja | Ob ein Tick bezahlt wird |

Die Leser stehen in `Ext/BuildingType/Body.cpp`; alle vier Werte sind
optional, ein fehlender Schlüssel behält den Bestandswert. Nur ein
BuildingType liest sie. `[General] Phobos=no` hält die gelesenen Werte
inaktiv; Bestandsdaten bleiben unverändert.

## Serviceperiode

`0x44C836` (`Ext/Building/Hooks.cpp`, UnitReload-Zweig) ersetzt die
Bestandsreparatur durch `rate = max(Units.RepairRate * 900, 1)`: bei jedem
`CurrentFrame % rate == 0` setzt das Gebäude `SeparateRepair`, geht seine
Funkverbindungen durch und sendet `REPAIR_TICK` an jede geerdete,
beschädigte Verbindung, die auf `NEED_TO_MOVE` mit ROGER antwortet. Ein
negativer Wert überspringt den Zweig; der Empfänger unterdrückt weiterhin
den normalen Tick, sodass das Gebäude nicht repariert, aber weiter lädt.

VERA implementiert das in
`sim/docking/airfield_reload.rs::periodic_unit_repairs`, geplant von
`periodic_repairs_for_dock` aus der Repair-KI des Gebäudes in jedem Frame.
Der Rückgabewert von `Mission_Repair` bleibt damit beim Bestand
(`ReloadRate * 900`) und die Lade-/Tankfrequenz ändert sich nicht, während
ein kürzerer eigener Reparaturtakt wirkt. Das Flag reist als
`RadioPayload::separate_repair()`.

`0x44B8F1` (Hospital) und `0x44BD38` (UnitRepair) laden
`Units.RepairRate.Get(Bestandswert)` statt des Regelfelds; VERA nutzt diesen
Wert für die Serviceschwelle in `sim/docking/hospital.rs` und
`sim/docking/building_dock.rs`. `0x44BAFA` (Armory) lädt
`[General] IRepairRate`; VERA wendet dort ebenfalls `Units.RepairRate` an,
wie für diesen Port verlangt (Phobos hakt selbst nur den Hospital-Zweig an).
Unter Ares behält `DockReloadTimers` für das Nachladen der Munition weiterhin
den eigenen `ReloadRate` jedes angedockten Flugzeugs, während der periodische
Zweig die Reparatur im Takt `Units.RepairRate` steuert (ein negativer Wert
schaltet die Reparatur ab, ohne das Nachladen zu verändern).

## Geparkte Flugzeuge

Phobos `BuildingClass_Mission_Guard_UnitReload` (Hook `0x44985B`) lässt einen
Flugplatz im Guard-Auftrag jedes Flugzeug mit Funkkontakt versorgen, das am
Boden steht. Das Original berücksichtigt nur einen Kontakt im Enter-Auftrag
innerhalb von 64 Leptons, und seine Nachladeabfrage fragt nur den ersten
Kontakt nach Munition und Ziel. Ein Flugzeug, das mit voller Munition auf
seinem Stellplatz beschädigt wurde, blieb deshalb beschädigt. VERA setzt das in
`sim/world/techno_ai/building_missions.rs::mission_guard` um.

Der Repair-Auftrag des Flugplatzes versetzt ein Flugzeug mit Ziel in Schlaf.
Phobos `AircraftClass_ReceiveCommand_QueryPreparedness` (Hook `0x41915D`) lässt
ihn ein Flugzeug, das mit dem Fokus seines Teams als Ziel schläft, freigeben,
sobald die Munition voll ist (`sim/docking/airfield_reload.rs`).

## Bezahlter Tick

`0x6F4D1A` (`TechnoClass_ReceiveCommand_Repair`) überspringt die Wirkung
eines normalen `REPAIR_TICK`, wenn der Absender ein `UnitReload`-Gebäude
mit gesetztem `Units.RepairRate` ist und `SeparateRepair` falsch ist.
Andernfalls liest es `Units.RepairStep.Get(Bestandsschritt)`,
`Units.RepairPercent.Get(RepairPercent)` und
`Units.UseRepairCost.Get(Kategorie != Infanterie)` und berechnet

```
cost = int((Cost / (Strength / (double)step)) * percent)
cost = max(cost, 1)
```

und heilt `max(step, 1)`. VERA hält das in
`sim/radio/receive.rs::unit_repair_terms`; `SeparateRepair` reist nur mit
dem periodischen Funkspruch.

## Kompatibilitätshinweise

- Phobos' `0x44C836`-Hook läuft nur, wenn `Mission_Repair` eingeplant wird.
  VERA führt den periodischen Zweig aus der Repair-KI in jedem Frame aus,
  damit ein kürzerer Takt als der Bestand wirkt; der Bestandsbesuch und die
  Ladefrequenz bleiben bei `ReloadRate * 900`.
- Der Armory-Tarif ist die gewünschte VERA-Erweiterung; Phobos' Hooks
  enthalten `0x44BAFA` nicht.
- Bestandsregeln schreiben diese Schlüssel nicht; Tests nutzen synthetische
  Regeln.
