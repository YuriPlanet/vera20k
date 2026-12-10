---
layout: default
title: "Optionales Ares-Tiberium, Erz und Erntemaschinen"
lang: de
---

# Optionales Ares-Tiberium, Erz und Erntemaschinen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Wenn ein Spiel Ares ([Ares](ares.md)) spielt, lässt jeder Build jeden `[Tiberiums]`-Typ seinen Schaden, seine Heilung und seine Kettenreaktionsexplosion auswählen, um Objekte Schaden zu erleiden, sich zu heilen, Tiberium zu verschütten und zu verlassen (und in Viszeroide zu zerfallen), um `ChainReaction=yes` Erz explodieren zu lassen, Harvester-Scans pro Typ abzustimmen und Raffinerien Erz in Silos lagern zu lassen (`Refinery.UseStorage`). Andere Spiele behalten das Lagermineral Anim.Start (`0x00424CE0`), Apply_area_damage Explodes tail (`0x0048A2D9`), UnitClass::Death_Explosion (`0x00738680`), Mission_Harvest und Slave-Miner-Scans.

```ini
[General]
TiberiumDamageEnabled=yes      ; Foot objects take damage on tiberium (no)
TiberiumHealEnabled=yes        ; TiberiumHeal= types heal in tiberium (no)
OverlayExplodeThreshold=50     ; Explodes= overlays need this damage (0)
RepairStopOnInsufficientFunds=no ; a broke human repair stays on (yes)
SmallVisceroid=VISC_SML        ; stock key: what a tiberium death becomes
LargeVisceroid=VISC_LRG        ; stock key: what two small ones merge into
TiberiumTransmogrify=40        ; stock key: its percent chance
[CombatDamage]
TiberiumExplosive=yes          ; stock key, now a harvester blast (needs Explosion=)
TiberiumExplosiveWarhead=HE    ; the blast's warhead (none)
[AudioVisual]
TiberiumExplosiveAnim=TWLT070  ; played at the blast (none)
[CrateRules]
RandomCrateMoney=900           ; Money crate top-up range
[TIB01]                        ; any tiberium [OverlayTypes] entry
ChainReaction=yes              ; stock key, now a chain-reacting cell
; map [Basic] TiberiumDeathToVisceroid=no turns the visceroid off (yes)

[Cruentus]                     ; any [Tiberiums] type
Damage=7                       ; else max(Power / 10, 1)
Warhead=TIBWH                  ; else C4Warhead
Heal.Step=5                    ; also Heal.IStep (infantry), Heal.UStep
Heal.Delay=0.02                ;   (units); else repair step, TiberiumHeal
ExplosionDamage=40             ; mineral anim blast, else
ExplosionWarhead=HE            ;   TiberiumExplosionDamage / C4Warhead
Debris.Chance=33               ; percent chance of a Debris anim (33)

[HARV]                         ; any TechnoType
TiberiumProof=no               ; default: all but infantry are proof
TiberiumRemains=yes            ; default: TiberiumHeal= with HealEnabled
TiberiumSpill=yes              ; a dying non-building spills its load
TiberiumTransmogrify=40        ; else [General]TiberiumTransmogrify
Harvester.LongScan=20          ; cells; also ShortScan, ScanCorrection
Harvester.TooFarDistance=8     ; cells
Harvester.KickDelay=200        ; frames; negative never kicks
[GAREFN]                       ; any refinery (or slave miner)
Refinery.UseStorage=yes        ; raw ore goes into the House's silos (no)
TiberiumSpill=yes              ; its destruction spills the store too
[General]
Message.SilosNeeded=MSG:Silos  ; read; its print is a client residual
```

## Wo VERA20K es besitzt

- `rules/ares_tiberium.rs`: TiberiumExt (`ExtMap.LoadFromINI @ 100508D0`, jeder erreichte `TiberiumClass::ReadINI` Exit, wird pro Durchgang des verarbeiteten Typs beibehalten), seine Getter (`100507A0..100508B0`), die RulesExt-Globals (`LoadBeforeTypeData @ 1002AB60`) und die TechnoTypeExt-Schlüssel (`1003DFB0`); Sprengköpfe und Animationen können nur gefunden werden. Der Retail `Power=`, `[General]TiberiumHeal`, `TiberiumTransmogrify` (auf Null gesetzt durch `1002C990`), `[CombatDamage]TiberiumExplosive` und TechnoType `TiberiumHeal=` werden nur in einem Spiel gelesen, das nach der Ares-Methode gelesen wird. `RandomCrateMoney` und `RepairStopOnInsufficientFunds` sitzen zusammen mit den anderen RulesExt-Steuerelementen in `rules/native_processing.rs`.
- `sim/anim_class.rs`: Die `Debris.Chance`-Ziehung des Minerals (`10050D50`, Haken `424DD3`) und sein `ExplosionDamage`/`ExplosionWarhead` (`10050DA0`, Haken `424EC5`).
- `sim/combat/world_receiver.rs`: `OverlayExplodeThreshold` (`1002C8E0`, Haken `48A2D9`); `TiberiumSpill` (`1004AEC0`, Haken `702200`) und `TiberiumRemains` (`1004B050`, Haken `702216`) im Empfangsschaden-Kill-Zweig über `sim/ares_tiberium.rs`.
- `sim/ares_tiberium.rs`: der Fußschaden (`10049280`, Haken `4D85E4`, von `FootClass::Per_Cell_Process`), die Fußheilung (`10014BA0`, Haken `4DA53E`, von der Fuß-KI nach TechnoAI) und die TiberiumExplosive-Explosion (`1004BD90`, Haken `738749`, im `Explosion=`-Block von `Death_Explosion`: eine Einheit mit kein `Explosion=` Eintrag explodiert nie). Tiberium wird über `Simulation::increase_tiberium_cells` platziert, das `CellClass::IncreaseTiberium @ 0x00487190` der Live-Karte wird auch von der Tiberium-Kiste verwendet.
- `sim/miner/`: `Harvester.*` ersetzt die Regelscans in Mission_Harvest (`1004D640`, `1004D680`, `1004D6D0`, `1004D710`) und die übersprungene Dock=-Schleife (`1004D6C0`, Hook `73E66D`); `sim/slave_manager.rs` der Slave-Miner scannt und kickt Verzögerungen (`1004D3F0..1004D5F0`).
- `sim/economy.rs`: der Unkrautspeicher des Hauses `+0x314` (`GiveWeed @ 0x004F9700`, Gesamtmenge und Prozentsatz bei `0x004F9750`); `sim/miner/refinery_dock.rs` füllt ihn aus einem `Weeder=`-Entlader (`0x0073E474`), und die Gebäude-Pip-Zeile liest ihn über `GetWeedStoragePercentage` (Phobos `Pips.Tiberiums.*`).
- `sim/crates/effects.rs`: RandomCrateMoney (`1002C8A0`, Hook `48248D`); `sim/production/production_repair.rs`: RepairStopOnInsufficientFunds (`10014630`, Haken `4509B4`).
- `sim/ares_tiberium.rs`: das Tiberium-Tod-Viszeroid (`TechnoExt::SpawnVisceroid @ 100468B0`, von `10049280`): Ein Satz `[General] SmallVisceroid` (veröffentlicht von `RulesTypeReferences`) erscheint nach einer `RandomRanged(0, 99) < TiberiumTransmogrify` Ziehung für das Haus des neutralen Landes bei den GetCoords des toten Fußes, es sei denn, eine Einheit hält die Zelle. Es benötigt `[Basic] TiberiumDeathToVisceroid` (Scenario+0x34B3, `Read_INI_Basic @ 0x00689E90`) der Karte, das `Set_Defaults @ 0x00683610` auf **true** zurücksetzt; `ScenarioSession` behält es (speichert und gehasht, wenn es falsch ist). `TiberiumTransmogrify=40` und `SmallVisceroid=VISC_SML` von Retail machen dies live, sobald ein Mod `TiberiumDamageEnabled=yes` setzt.
- `sim/visceroid.rs`: die Zusammenführung (`UnitClass_UpdatePosition_Visceroid @ 1004C530`, Haken `0x739F21`, im Ankunftsarm von Per_Cell_Process). gamemds UpdateVisceroid sendet ein kleines Visceroid an ein anderes und lässt es in dessen Zelle ([dormant-stock-rules.md](dormant-stock-rules.md#visceroids)); dort angekommen, verlässt der Sucher das Spiel und der andere wird zu `[General] LargeVisceroid` (veröffentlicht von `RulesTypeReferences`) mit voller Stärke, von einem bloßen Typladen: Wie in Ares werden die Typanzahlen seines Hauses nicht auf den neuen Typ verschoben.
- `sim/ares_tiberium.rs`: `CellChainReact` (`10050DD0`), Ares' Rumpf für den Original-RET bei `CellChainReaction__Request @ 0x00489270`. Eine `ChainReaction=yes`-Tiberiumzelle mit Dichte 2+ reagiert mit einer Wahrscheinlichkeit von `RandomRanged(0, 99) < 5 * density`. Sie verliert die Hälfte ihrer Dichte, spielt die Schadensanimation des Explosion-Sprengkopfs für `4 * Power * loss` ab und verursacht `Power * loss` über `Apply_area_damage` (Tiberium bleibt unberührt). Auf dichten Nachbarn setzt sie verzögerte `INVISO`-Animationen (80 %, `RandomRanged(15, 120)`), und eine ausgewachsene Zelle meldet sich erneut zum Wachstum an (`AddToGrowthQueue @ 0x007235A0`). Aufrufer: Apply_area_damages Ausbreitungsschritt vor dem Reduce_Tiberium der Zelle (`DamageArea_ChainReaction`, `10051000`, Haken `48964F`, `combat/world_receiver.rs collect_area`), dem SpawnsTiberium-Geländetod (`0x0071BACD`, gleiche Datei) und dem Wellenzellenschwanz (`0x0075F44A..0x0075F45F`, `world/mod.rs`). Im Retail gibt es kein `ChainReaction=yes` Tiberium-Overlay.

- `sim/ares_tiberium_storage.rs`: Raffinerielager. `AresTiberiumStorage`, aufbewahrt in der Brieftasche jedes Hauses (`sim/economy.rs`), besitzt den Hausladen (`+0x2FC`) und den Laden (`+0x33C`) jedes seiner Gebäude im Spiel; Limbo übergibt den Laden eines Gebäudes an seinen `BuildingStorage`, dessen Kunst (Raffinerieebenen, `SiloDamage=`-Frames) das Hauptbuch liest, während das Haus es hält. `TechnoExt::DepositTiberium @ 10044230` ersetzt beide Raffineriezahlungen (`miner::pay_refinery_owner`: das Entladen der Einheit, Haken `73E4A2`, und das `RefineTiberium @ 100461B0` des Sklaven, Haken `522D75`). Der Reinigungsbonus und — ohne `Refinery.UseStorage` — der Rohbetrag zahlen `ftol(amount * Value * IncomeMult)` in bar über `Add_Credits`, ohne **Punktzahl** für irgendeine Raffinerie. Eine `UseStorage`-Raffinerie übergibt die Rohmenge an `GiveTiberium`, was Ares' `10024290` (Haken `4F9610`) ergibt: Punktestand `ftol(amount * 5)`. Eine Kampagne oder ein menschliches Haus füllt seine `Storage=`-Gebäude auf der Karte in der Reihenfolge Haus+68 bis zur freien Kapazität (`+0x310` minus der gespeicherten Gesamtmenge; der Rest geht verloren); jedes andere Haus nimmt Bargeld. Ein Schalter bringt die Geschäfte zum Leben: Das Geld des Spiels nimmt seine Ares-Form an (`RuleSet::ares_form`), die die Einzahlung, die Auszahlung des Verkaufs, die Zusammenführung, die Auszahlung, der Spill und der Silo-Nörgler unten alle erfordern. Jeder Build portiert auch die Originalzweige, die die Speicher lesen; an einem Spiel mit leeren Speichern ändern sie nichts. Dazu gehören: Spend_Moneys Drain (`0x004F97DD..0x004F9925`, einzelne Einheiten zu je `ftol(Value * IncomeMult)`, der Überschuss zurück als Restbetrag), Available_Moneys `GetTotalAsInt(+0x2FC) * IncomeMult` (`0x004F6990`, `0x006C9600`), die Added_To_Game-Zusammenführung (`0x00502B83`), die Removed_From_Game-Auszahlung (`0x00502801..0x00502821`, aufgerufen von Limbo und ChangeOwner) und die Store-Auszahlung des Verkaufs über GiveTiberium (`0x0044A232..0x0044A285`, `production/production_sell.rs`). `[Basic] FillSilos=` (`Fill_In_Data 0x00684F02..0x00684F7C`, `sim/scenario_post_map.rs`) gibt jedem Haus jeweils eine Einheit über GiveTiberium, während sein Startgeld, ein Budget, das die `Value=` Einheit des ersten Typs verliert, diesen Wert überschreitet und der verfügbare_Speicher (`0x004F69D0`) positiv bleibt: Eine Kampagne oder die Silos eines menschlichen Hauses füllen sich, jedes andere Haus wird bar bezahlt. Jeder GiveTiberium-Aufrufer nimmt `Simulation::tiberium_gift`, das Ares‘ Rumpf oder den Standardrumpf auswählt (FillSilos liest ihn einmal pro Haus). Ein zerstörtes Gebäude verliert `ceil` jedes Slots aus seinem Vorrat und dem des Hauses (`10023DA0`, Haken `441B30`, `combat/destruction_effects.rs`); mit `TiberiumSpill` zieht jede Einheit `RandomRanged(256, 768)` und zieht in eine Richtung (`0x0049F420`, zellzentriert) und lässt dort ein Tiberium seines Slots wachsen. `UpdateAllSilos @ 0x004F9970` markiert nur `SiloDamage=` Gebäude zum Neuzeichnen. Der Silo-Nörgler (`10024AE0`, Haken `4F8C23`, `sim/house_eva.rs`): Wenn der Sprech-Timer abgelaufen ist, spricht eine Kapazität über 50 innerhalb von 30 der gespeicherten Gesamtmenge `EVA_SilosNeeded` und aktiviert den Timer erneut. Keine Retail-Raffinerie-Sets `Refinery.UseStorage`, aber die Raffinerie-Lagerstätte jedes Ares-Builds bringt jetzt keine Punkte.

## Hakendispositionen

| Haken | Ares.dll | Name | Disposition |
|---|---|---|---|
| `489270` | `10050DD0` | CellChainReact | Portiert (`ares_cell_chain_react`) |
| `48964F` | `10051000` | DamageArea_ChainReaction | Portiert (`ares_area_damage_chain_reaction`) |
| `739F21` | `1004C530` | UnitClass_UpdatePosition_Visceroid | Rest: benötigt viszeroide KI auf Lager |
| `4F9610` | `10024290` | HouseClass_GiveTiberium_Storage | Portiert (`give_tiberium`, `tiberium_gift`) |
| `73E4A2` | `10024BC0` | UnitClass_Mi_Unload_Storage | Portiert (`ares_deposit_tiberium`) |
| `522D75` | `10024B60` | InfantryClass_Slave_UnloadAt_Storage | Portiert (`ares_deposit_tiberium`) |
| `441B30` | `10023DA0` | BuildingClass_Destroy_Refinery | Portiert (`ares_destroy_refinery_storage`) |
| `4F8C23` | `10024AE0` | HouseClass_Update_SilosNeededEVA | Portierte EVA-Leitung; Nachrichtendruckrest (Client) |
| `44D755` | `10013FD0` | BuildingClass_GetPipFillLevel_Tiberium | Rest: Speicher-Pips (Client) |
| `709B4E` | `100148B0` | TechnoClass_DrawPipscale_SkipSkipTiberium | Rest: Speicher-Pips (Client) |

## Nicht abgedeckt

- Visceroid-Verschmelzung (`UnitClass_UpdatePosition_Visceroid`, `1004C530`, Haken `739F21` in `UnitClass::PerCellProcess @ 0x00739EC0`): Ein SmallVisceroid, das in der Zelle des kleinen Visceroids ankommt, auf das es zusteuert (sein Ziel), verwandelt dieses in `[General] LargeVisceroid` mit voller Stärke und UnInits. Nur der Retail `UnitClass__UpdateVisceroid` (aufgerufen von `UnitClass::AI @ 0x007360C0`) gibt einem Visceroid ein solches Ziel, und VERA hat keinen Port davon, sodass die Zusammenführung nie ausgeführt werden könnte. Der Retail definiert keine `SmallVisceroid=yes` Einheit.
- Speicher-Pips (Client): `10013FD0` (Hook `44D755`) füllt die Tiberium-Pips eines Gebäudes aus seinem Speicher über `Storage=` oder aus dem `GetStoragePercentage @ 0x004F6E70` des Hauses für einen Typ ohne Speicher; `100148B0` (Hook `709B4E`) zeichnet die Tiberium-Pip-Skala auf einer Raffinerie oder einem Ressourcenziel mit `Storage=` nur mit `Refinery.UseStorage` (andere Gebäude immer). VERAs Pip-Zeichnung (`app/presentation/ ui_overlays.rs`, Lager `0x00709B61`) reproduziert diesen Gebäude-Skip außer der Phobos-Weeder-Zeile ([phobos-pip-scale.md](phobos-pip-scale.md)); die gewöhnliche Ares-Speicherfüllung ist nicht portiert, und die Retail-Frachtfüllung dient nur Nicht-Gebäude-Zeilen.
- `Message.SilosNeeded` wird gelesen, aber nicht gedruckt: Der Nörgler benötigt ein Sim-Ereignis, das eine Nachrichtenzeile in der Farbe des Hauses (MessageDelay) zur Nachrichtenliste des Clients überträgt; es wird nur die EVA-Leitung abgespielt.
- Der `keepTiberium`-Zweig von Removed_From_Game (löst einen Laden aus, ohne den Laden des Hauses zu berühren) hat keinen VERA-Aufrufer.
- Ein Slot-Index über 4 (ein fünfter `[Tiberiums]`-Typ) indiziert nativ über den Vier-Slot-Speicher hinaus; VERA speichert nichts davon (die Häuser werden bar bezahlt).
- Eine Heilungsverzögerung unter einem Frame wird nativ durch Null geteilt (ein Absturz); VERA heilt nichts.
- SpawnVisceroid behält ein Objekt, dessen Put fehlschlägt (3.0 verliert es); VERA löscht es. Ein explizites `ExplosionWarhead=none` übergibt dem Anim-Selektor von CellChainReact und Apply_area_damage nativ einen Null-Sprengkopf; VERA spielt und gibt nichts aus.
