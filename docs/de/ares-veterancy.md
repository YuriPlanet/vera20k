---
layout: default
title: "Optionale Ares-Veteranenausbildung, Akademien, Bauzeit und Klonen"
lang: de
---

# Optionale Ares-Veteranenausbildung, Akademien, Bauzeit und Klonen <a id="optional-ares-veterancy-academies-build-time-and-cloning"></a>

[English](../ares-veterancy.md) · [简体中文](../zh-CN/ares-veterancy.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Wenn in einem Spiel Ares ([Ares](ares.md)) gespielt wird, können die Typen bei jedem Build auswählen, wie sie Erfahrung sammeln, was eine Beförderung bewirkt, wie lange sie zum Erstellen brauchen und wo sie geklont werden. Andere Spiele behalten den Stock Kill Award (`0x00702E9D`), den Promotion-Detektor (`0x006FA054`), den Time_To_Build (`0x006F47A0`), den FactoryPlant-Faktor (`0x0050BEB0`) und die Cloning Vat-Schleife.

```ini
[AudioVisual]
VeteranFlashTimer=0                ; a veteran's flash (elite: EliteFlashTimer)

[APC]                              ; any TechnoType
Promote.VeteranType=APC2           ; converted in place on promotion
Promote.VeteranExperience=0.5      ; added after a conversion, capped
Promote.IncludePassengers=yes      ; trainable passengers share the rank
Promote.VeteranFlash=10            ; also Promote.EliteType/Experience/Flash
EVA.VeteranPromoted=none           ; default EVA_UnitPromoted
Experience.PromotePassengers=yes   ; also FromPassengers, PassengerModifier,
Experience.SpawnModifier=1.0       ;   SpawnOwnerModifier, MindControl*Modifier,
Experience.FromAirstrike=no        ;   FromAirstrike, AirstrikeModifier
BuildTime.Speed=0.5                ; also Cost, LowPowerPenalty, MinLowPower,
FactoryPlant.Multiplier=1.0        ;   MaxLowPower, MultipleFactory
Cloneable=yes
ClonedAt=NACLON                    ; else vats (infantry) or CloningFacility
ClonedAs=INIT

[ACAD]                             ; BuildingType
Academy.InfantryVeterancy=1.0      ; also Aircraft/Vehicle/BuildingVeterancy
Academy.Types=E1                   ; empty: every type
Academy.Ignore=E2
CloningFacility=yes                ; clones vehicles of its Naval=
```

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ares_veterancy.rs`, `rules/ares_production.rs`: Die TechnoTypeExt- und BuildingTypeExt-Lesevorgänge (Ares `1003DFB0`, `1000DD40`), RulesExt `VeteranFlashTimer` (`1002AB60`) und die ClonedAt/CloningFacility-Validierung (`100677B0`). Die EVA-Hinweise sind mit den anderen EVA-Referenzen verknüpft.
- `sim/ares_veterancy.rs`: `UpdateVeterancy` (`10046AF0`, Hook `0x006FA054`) und die Akademieliste und der Bonus (`10022760`, `10020750`; Hooks `0x00446366`, `0x00445905`, `0x00448AB2`, `0x004491D5` und die InitFromType-Hooks, angewendet bei `world_spawn/construction.rs`).
- `sim/combat/record_kill.rs`: Wer erhält Erfahrung durch einen Kill (`1004EEF0`, Haken `0x00702E9D`) und AddExperience (`1004EE30`).
- `sim/production/factory.rs`: GetBuildSpeed ​​(`10041D40`) und GetBuildTime (`10041AB0`); `rules/ruleset.rs` HouseCostFactors: GetCostMult (`10041780`); `sim/production/production_queue.rs`: KickOutClones (`100127C0`, Hooks `0x00444DBC`, `0x004445F6`, `0x0044441A`, `0x004449DF`).

## Nicht abgedeckt <a id="not-covered"></a>

- Reverse Engineering ist eine eigene Kette ([ares-reverse-engineering.md](ares-reverse-engineering.md)).
- `IKnowWhatImDoing` ist der Platzierungsbereich von VERA: Vorplatzierte Kartenobjekte überspringen Akademien, da sie darin gelesen werden.
