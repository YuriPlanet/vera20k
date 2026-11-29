---
layout: default
title: "Optionale Infiltration und Sabotage des Ares-Gebäudes"
lang: de
---

# Optionale Infiltration und Sabotage des Ares-Gebäudes <a id="optional-ares-building-infiltration-and-sabotage"></a>

[English](../ares-infiltration.md) · [简体中文](../zh-CN/ares-infiltration.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Wenn ein Spiel Ares ([Ares](ares.md)) spielt, lässt jeder Gebäudetyp einen Gebäudetyp auswählen, was ein Spion damit macht, und lässt Infanterie Gebäude beim Betreten in die Luft sprengen. Andere Spiele behalten die ursprüngliche einarmige Infiltration bei (`BuildingClass::Infiltrate @ 0x004571E0`).

```ini
[BANK]                                  ; rulesmd.ini BuildingType
SpyEffect.Custom=yes                    ; the Ares arms replace the original one
SpyEffect.StolenMoneyPercentage=25%     ; a float; StolenMoneyAmount caps it
SpyEffect.StolenMoneyAmount=2000
SpyEffect.PowerOutageDuration=900       ; frames
SpyEffect.SabotageDelay=-1              ; negative: [General] C4Delay
SpyEffect.SuperWeapon=NukeSpecial       ; granted to the spy, one time unless
SpyEffect.SuperWeaponPermanent=no       ;   permanent
SpyEffect.NavalVeterancy=yes            ; also Unit/Infantry/Vehicle/Aircraft/Building
SpyEffect.RevealProduction=yes
ImmuneToSaboteurs=no                    ; unset: immune unless CanC4 and not civilian

[DEMO]                                  ; InfantryType
Infiltrate=yes
Saboteur=yes                            ; plants a C4Delay charge and is spent
```

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ares_infiltration.rs`: jeder `SpyEffect.*` Schlüssel und `ImmuneToSaboteurs`, gelesen pro Regeldurchgang in der Befehl der DLL (Ares `1000DD40`) und `IsSabotagable` (`1000D790`). `Saboteur=` wird mit den anderen TechnoType-Erweiterungsschlüsseln in `rules/object_type.rs` gelesen.
- `sim/spy_infiltration.rs`: `InfiltratedBy` (`10012000`, Haken `0x004571E0`): Der Spion eines verbündeten Hauses ändert nichts, ein benutzerdefinierter Typ übernimmt für jeden Ares-Arm seinen Schlüsselnamen (Umhüllung, Stromausfall, Super-Reset und Gewährung, C4-Sicherung, Geld, Veteranenstatus, aufgedeckte Produktion), und die App wählt die EVA-Linien pro Arm aus. Die Marine-, Flugzeug- und Bauveteranen des Hauses leben in `HouseState`; construction und der Elite-Cameo-Auftritt der Seitenleiste lasen sie (Ares `100237C0`, `10023600`, `100236D0`, `1003D800`).
- `sim/world/world_orders.rs`: `GetInfiltrateAction` (`100252D0`) entscheidet über den Klick (`0x0051EE6B`), den Gang zum Ziel (`0x0051B2CB`), den Angriffsstoß (`0x007004AD`) und die Ankunft (`0x00519FF8`); `sim/c4_plant.rs` pflanzt einen Saboteurangriff.

## Nicht abgedeckt <a id="not-covered"></a>

- `SpyEffect.RevealRadar`/`KeepRadar` Fügen Sie den Spion nur zum DisplayProductionTo des Gebäudes hinzu: VERA behält kein RadarVisibleTo bei, sodass der Spion die Sicht des Eigentümers nicht sieht.
- `Cursor.Spy` anders als die Standardeinstellung `Enter`.
- Der Produktions-Cameo der enthüllten Fabrik, `EnemyUIName` und die Beobachterarme des Statustextes.

`SpyEffect.StolenTechIndex` (BuildingTypeExt +0xBC, eingelesen in `1000DD40` nach `SpyEffect.SuperWeaponPermanent`) wird portiert: Eine nicht leere Liste ersetzt den 32-Bit-Satz des Typs durch die Bits seiner Indizes unter 32. `10012000` ODER verknüpft den Satz mit HouseExt StolenTech (+0x40, `HouseState::steal_ares_tech`, einmal gespeichert und gehasht). ungleich Null), fordert eine erneute technische Überprüfung an und spielt `EVA_TechnologyStolen` an den Besitzer und `EVA_BuildingInfiltrated` und `EVA_NewTechnologyAcquired` an den Spion, nachdem der Stromausfall aktiviert wurde. `Prerequisite.StolenTechs` verbraucht es (`docs/ares-prerequisites.md`). `Fake=` (BuildingTypeExt +0x5F) beschriftet das ausgewählte Gebäude `TXT_FAKE` in DrawExtraInfo `10015F10` (Hook `0x70AA60`, `ui_overlays::build_building_status_render_instances`) anstelle seiner Macht-, Geld- und PRIMÄR-Texte; nichts anderes in Ares 3.0 liest es.
