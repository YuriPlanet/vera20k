---
layout: default
title: "Ares-Strahlungsarten"
lang: de
---

# Ares-Strahlungsarten <a id="ares-radiation-types"></a>

[English](../ares-radiation.md) · [简体中文](../zh-CN/ares-radiation.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Installed Ares 3.0 verfügt über keinen Live-Strahlungsmechanismus. Die wiederhergestellte Quelle enthält immer noch `Enum/RadTypes.cpp`` (`eine `[RadiationTypes]`-Aufzählung mit `Warhead`, `Color`, `DurationMultiple`, `ApplicationDelay`, `LevelMax`, `LevelDelay`, `LightDelay`, `LevelFactor`, `LightFactor` und `TintFactor`) und einen Waffenzeiger `Rad_Type`, aber die 3.0-DLL liest keines davon:

- `RadType::LoadFromINI` fehlt in der DLL. Es existieren nur die Konstruktoren `10008A90`, `LoadFromStream` `10008C50` und `SaveToStream` `10008DD0` und die einzige Zuweisung ist `LoadHelper::Process<RadType>` `10004100`, die das Array aus einem gespeicherten Stream neu aufbaut. RulesExt:: LoadBeforeTypeData (1002AEF0) lädt die allgemeinen Voraussetzungen, Rüstungen, Cursor und Tunnel, niemals `RadType::LoadFromINIList`. Keine DLL-Funktionsreferenzen `DurationMultiple`, `ApplicationDelay`, `LevelMax`, `LightDelay`, `LevelFactor` oder `TintFactor`.
- `WeaponTypeExt::ExtData::LoadFromINIFile` (`10055520`) liest keinen `RadType` Schlüssel; `Rad_Type` (+0xAC) wird vom Konstruktor `100548B0` gelöscht und nur serialisiert.
- Jeder RadSite-Consumer von `Rad_Type` in `Ext/WeaponType/Hooks.RadSite.cpp` (`4691D5`, `65B593`, `65B5CE`, `65B63E`, `65B6A0`, `65B6CA`, `65B6F2`, `65B73A`, `65B843`, `65B8B9`, `487CB0`) ist auskommentiert und fehlt in der 3.0-Hook-Tabelle.

Ein Spiel, das Ares spielt, behält also den Einzelhandelsradiationsbesitzer (`sim::radiation`, Regeln `Rad*` Schlüssel) und liest weder `[RadiationTypes]` noch Waffe `RadType=`. Ein `phobos`-Build behält den Phobos-Besitzer (`rules::phobos_radiation`, `docs/phobos-custom-radiation.md`) genau wie in jedem anderen Spiel darin; Es gibt keinen zweiten Katalog zum Zusammenführen.

| gamemd-Hook | Ares.dll | Name | Disposition |
| --- | --- | --- | --- |
| `0x65B5FB` | `10056DB0` | RadSiteClass_Radiate_UnhardcodeSnow | portiert: `RadSite::activate_light` überspringt den Snow-Theater-Rot/Blau-128-Austausch, wenn das Spiel Ares | spielt

Rückstände: keine im Umfang. Die aufgeführten Schlüssel haben in Ares 3.0 keine Wirkung.
