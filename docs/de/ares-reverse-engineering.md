---
layout: default
title: "Ares Reverse Engineering, Einheitenverkauf, produziertes Geld und das Secret Lab"
lang: de
---

# Ares Reverse Engineering, Einheitenverkauf, produziertes Geld und das Secret Lab <a id="ares-reverse-engineering-unit-sale-produced-cash-and-the-secret-lab"></a>

[English](../ares-reverse-engineering.md) · [简体中文](../zh-CN/ares-reverse-engineering.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Jeder Build führt diese Kette aus, wenn das Spiel Ares ([Ares](ares.md)) spielt. Andere Spiele verwenden keinen seiner Schlüssel und behalten das Stock-Grinding bei, das reine Gebäude-SELL-Event, Stock-ProduceCash und die Stock-Secret-Lab-Ziehung allein.

## Reverse Engineering <a id="reverse-engineering"></a>

Ein Opfer landet in einem `ReverseEngineersVictims=yes` Gebäude (BuildingExt::ExtData::ReverseEngineer `10012E00`), dessen Typ `CanBeReversed=yes` (Standard) ist, und zeichnet `ReversedAs=` (oder einen eigenen Typ) in der HouseExt `ReverseEngineered` Liste des Mühleneigentümers auf (`+0x34`, HouseExt::ExtData::ReverseEngineer `10022360`): `sim/reverse_engineering.rs`, Zustand in `HouseState::ares_reverse_engineered` (gespeichert, gehasht, solange es nicht leer ist). Wenn der Typ zuvor nicht erstellbar war (PrereqValidate `10021B00`, `production::can_build`), wird House+1FC festgelegt. Die beiden Haken laufen zuerst im PerCellProcess-Schleifarm (`building_entry::foot_per_cell_eaten`):

- `0x5198AD` / `100498D0` (Infanterie) und `0x73A1BC` / `1004C460` (Fahrzeuge): Reverse Engineer; Bei der Aufnahme hört der Spieler des Besitzers des Opfers `EVA_ReverseEngineeredInfantry` (oder `...Vehicle`) und `EVA_NewTechnologyAcquired`, und der Tag des Schleifers löst Ereignis 80 (Quelle des Opfers) und dann 79 aus. Der Fahrzeugarm gibt dann seinen Entführer (Captor InfantryType, Techno `+0x338`) an den Besitzer des Schleifers zurück (#368).
- Anforderungen erfüllt (`10021FF0`) antwortet Überschrieben für einen aufgelisteten Typ: Der Typ überspringt seine Voraussetzungen, Tech-Level und Hauslisten, benötigt aber weiterhin eine Fabrik und das Build-Limit (`production::requirements_met`, gefragt von `production::can_build`).
- Triggerereignis 78 fragt nach der Liste des Triggerhauses (`trigger_runtime_ares`); `SpyEffect.UndoReverseEngineer` (`10012000`) leert es und setzt Haus+1FC (`spy_infiltration`).

## Verkauf von Einheiten auf einem Depot <a id="unit-sale-on-a-depot"></a>

- FootClass::CanBeSold (`0x004D9E70`) ist `production::foot_can_be_sold`: eine Einheit oder ein Flugzeug, deren erster Funkkontakt ein Gebäude mit `UnitSell.Get(UnitRepair)` ist und deren Typ `Unsellable.Get([General] UnitsUnsellable)` fehlt (Hook `0x4D9EBD`, `10048FD0`), innerhalb von 0x80 Leptonen von der Dockkoordinate des Gebäudes dafür (Hook `0x4D9EE1`, `1005CA30`).
- Der Verkaufsmodus über einem solchen eigenen Objekt zeigt SellUnit (Hook `0x6929FC`, `10057E70`, `app/input/cursor.rs`) und der Klick stellt das SELL-Ereignis in die Warteschlange (`app/input/commands.rs`, BandBox_LeftUps Aktion 0xD-Arm).
- Der Einheitenarm des SELL-Events (`0x004C6F5A..0x004C6F96`, `world_commands`) ruft On_Sold (`0x004D9F70`, `production::foot_on_sold`, gemeinsam mit dem Computerverkauf des Depots) auf, wenn ein Gebäude in der Zelle der Einheit steht: `EVA_UnitSold` und `SellSound` für den Spieler des Besitzers, die Rückerstattung, Stun, Limbo, UnInit.

## Bargeld produziert <a id="produced-cash"></a>

Beide serienmäßigen ProduceCash-Blöcke werden ersetzt (`credit_income`):

- `0x43FD2C` / `100146E0`: der Typ (`+0x6D0`) und jedes installierte Upgrade (BuildingExt-Timer `+0x54/+0x60/+0x6C`, gespeichert, nach dem Start gehasht) mit einem positiven `ProduceCashDelay` Neustart eines Timers mit einem Frame oder keinem verbleibenden für `delay + 1` Frames, wobei ihr `ProduceCashAmount` bezahlt wird, wenn einer übrig war. Ein Betrag ungleich Null geht an einen nicht passiven Eigentümer eines Betriebsgebäudes.
- `0x4482BD` / `10013D40`: Bei der Erfassung aus einem `MultiplayPassive` Haus fügen der Typ und Upgrades mit einem Start oder einer Menge ihren Start hinzu und starten ihre Timer neu; Ein Betrag ungleich Null geht an einen nicht passiven neuen Eigentümer.
- `ProduceCashDisplay` (`100117C0`) fügt jede Zahlung der schwebenden Geldanzeige des Gebäudes hinzu (`sim::bounty`).

## Geheimlabor <a id="secret-lab"></a>

Der Place-Hook (`0x445F80` / `100100B0`, am Eintrag von `Simulation::grand_opening`, erfasst und wiederholte Aufrufe eingeschlossen) führt UpdateSecretLab (`10013700`, `sim::secret_lab`) für einen `SecretLab=`-Typ aus, bevor er Fabrikpläne gewährt:

- Nichts für ein Haus, dessen Land `MultiplayPassive` ist, einen Typ mit einem festen `SecretInfantry=`/`SecretUnit=`/`SecretBuilding=` oder ein Labor, das bereits gerollt ist (BuildingExt `+0x50`, `GameEntity::ares_secret_lab_placed`, gespeichert und gehasht, sobald es festgelegt ist), es sei denn, sein Typ hat `SecretLab.GenerateOnCapture`.
- Die Optionen sind `SecretLab.PossibleBoons` (NullableVector, `1000EA30`, `<default>` setzt es zurück), wenn sie festgelegt sind, andernfalls `[General]` SecretInfantry, SecretUnits und SecretBuildings in dieser Befehl; AddToOptions (`10011340`) behält einen Typ bei, dessen `SecretLab.RequiredHouses` (Standard alle) und `SecretLab.ForbiddenHouses` (Standard keine) das Länderbit des Besitzers (ReadHouseTypesList `0x4750D0`) hat und dessen Anforderungen erfüllt (`10021FF0`, `production::requirements_met`, die Qualifikation, nach der `can_build` fragt) verboten oder unvollständig ist: ein Typ, dessen Anforderungen der Besitzer erfüllt (Vollständig; Voraussetzungen werden nicht abgefragt) oder ein rückentwickeltes, überschriebenes oder von einem Labor gewährtes (auch dieses) scheidet aus.
- Ein Szenario `RandomRanged(0, n - 1)` wählt Gebäude+6F4 und setzt `+0x50` (keine Auslosung für eine Option; keine und das Labor bleibt für keine Option geöffnet).

Die Stock-Startup-Ziehung (`68C050`, Post_Map_Init) ist nicht gebunden und überschreibt immer noch den Segen jedes Labors; Ares' Buf_General legt die benötigte Anzahl fest. Auf Einzelhandelskarten würfeln daher die neutralen (passiven) Labore, wenn sie zum ersten Mal erobert werden, und zwar von den Typen, die der Entführer noch nicht bauen kann.

## Haken und Reste <a id="hooks-and-residuals"></a>

| Haken | Ares.dll | Name | Disposition |
|---|---|---|---|
| `0x5198AD` | `100498D0` | InfantryClass_UpdatePosition_EnteredGrinder | portiert: `reverse_engineering` |
| `0x73A1BC` | `1004C460` | UnitClass_UpdatePosition_EnteredGrinder | portiert: `reverse_engineering` |
| `0x4D9EBD` | `10048FD0` | FootClass_CanBeSold_SellUnit | portiert: `production::foot_can_be_sold` |
| `0x4D9EE1` | `1005CA30` | FootClass_CanBeSold_Dock | portiert: `production::foot_can_be_sold` |
| `0x6929FC` | `10057E70` | DisplayClass_ChooseAction_CanSell | portiert: Einheits-/Flugzeugarm; Der Bauarm ist die Standardlösung |
| `0x43FD2C` | `100146E0` | BuildingClass_Update_ProduceCash | portiert: `credit_income::produce_cash_step` |
| `0x4482BD` | `10013D40` | BuildingClass_ChangeOwnership_ProduceCash | portiert: `credit_income::produce_cash_on_owner_change` |
| `0x445F80` | `100100B0` | BuildingClass_Place (UpdateSecretLab `10013700`) | portiert: `secret_lab::ares_update_secret_lab` |

Restbestände:

- Die Antworten Unbuildable (`Prerequisite.RequiredTheaters`), `Prerequisite.Negative` (Verboten) und `Prerequisite.StolenTechs` (Unvollständig) von RequirementsMet werden portiert (`docs/ares-prerequisites.md`); Die erneute Reverse-Engineering-Überprüfung fragt nun „RequirementsMet“ nach dem Datensatz und überspringt „Haus+1FC“ unter „Unvollständig“, wie es `10022360` tut.
- Die drei Debug-Protokollzeilen von UpdateSecretLab werden nicht portiert.
- `ReverseEngineered` enthält Typidentitäten als Kategorie und Regel-ID; Ares enthält Typzeiger. Äquivalent innerhalb eines Regelregisters.
- UpdateSecretLab ist die einzige RNG-Ziehung der Kette (oben); Kein Arm löst sich. Die ProduceCash-Timer sind die Timer-Schreibvorgänge der Kette, und die Tag-Ereignisse der Mühle können Triggeraktionen ausführen.
