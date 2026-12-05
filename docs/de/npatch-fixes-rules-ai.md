---
layout: default
title: "NPatch-Korrekturen: Regeln und KI"
lang: de
---

# NPatch-Korrekturen: Regeln und KI

Teil der NPExt-Fehlerbehebungs-Ketten; siehe [NPatch-Funktionen und NPExt-Korrekturen](npatch-features.md).

## Regeln und wiederholte INI-Lesevorgänge

- #2928 (NPExt-Eintrag 5): Ein `[General]`-Durchlauf ohne `PrismSupportModifier=` behält den gespeicherten Prozentsatz exakt, statt ihn erneut mit 100 zu multiplizieren (`ReadGeneral67114F`, Skalierung bei `0x0067116E`). Ein Ares-Build behält Ares' eigene Neuskalierung (`RulesClass_Addition_General_PrismSupportModifier`, `0x1005D040`), die die meisten Werte pro schlüssellosem Durchlauf um eins kürzt.
- #2929 (NPExt-Eintrag 88): Ein Rules-Durchlauf ohne `Pip=` und ohne `OccupyPip=` behält das gespeicherte Bild. `ReadPip` (`0x004748A0`) leitet seinen `ReadString32`-Standard aus dem Slot des gespeicherten Bildes im benachbarten Namensarray ab (`0x0081B9B0`), sodass Bild 3 bei jedem Durchlauf erneut „red" las und 11/12 Ammo/Tiberium, wodurch das Pip driftete. Der Process-Eigentümer entscheidet den Schalter vor dem ersten Durchlauf aus dem Ebenenstapel (`NPatchInputs::fixes_from_layers`, derselbe Eigentümer, den `RuleSet::npatch_fixes` nach der Projektion liest) und reicht ihn an den Typ-Prozessor; ein gespeicherter Name wird weiterhin gescannt, ein unbekannter Name liefert weiterhin 1. Der erste Durchlauf bleibt unverändert.

## Superwaffe und KI-Strategie

- #2933 (NPExt-Eintrag 86): Die Startzuweisung des Geheimlabors zieht gleichmäßig über die verbleibenden Möglichkeiten, entfernt die gewährte und füllt die ganze Liste für weitere Labore neu. Natives `AssignSecretLabProduction68C050` (`68C112..68C1B5`) verwendet die gezogene Position gegen die ursprünglichen Arrays — schrumpfender Bereich, doppelte Vergaben — und kehrt früh zurück, wenn Labore die Typen übersteigen, sodass jedes Labor untätig bleibt. NPExts genaue Neufassung wurde nicht disassembliert; dies implementiert den korrigierten Vertrag, den der Bericht beschreibt. Die Ziehbereiche entsprechen dem nativen Verhalten, solange Labore die Typen nicht übersteigen; jedes neu gefüllte Labor fügt eine Ziehung hinzu.
- #2935 (NPExt-Eintrag 9): Die Auswahl des KI-Superwaffen-Sammelpunkts (`AI_FindBestRallyTarget50CBF0`, Auswahl `0x0050CF38..0x0050D16B`) überspringt einen vollständig getarnten Eintrag, statt dessen `RandomRanged(0, best + 10)`-Ziehung jeden echten Kandidaten schlagen zu lassen.
- #2936 (NPExt-Eintrag 11): Ein vorab ausgewählter ChronoWarp-Klick wird abgelehnt, ohne Schreibvorgang, solange die zugehörige Sphere gehalten wird (IsSuspended, das `Update_Owned_Supers @ 0x0050AF10` auf der IsPowered-Sphere bei Niedrigenergie oder fehlendem Online-Anbieter setzt). Natives `Fire_SW @ 0x004FAE50` startete den Warp über ClickFires PostClick-Ausnahme (`0x006CB933..0x006CB95F`) und löschte dann die Bereitschaft der Sphere und startete ihren Countdown neu, während sie gehalten wurde (`0x004FAEA6..0x004FAEC1`).
- #2938 (NPExt-Eintrag 80): Der Flächenschaden des Psychic-Dominator-Schlags bucht seine Abschüsse auf den Besitzer des Dominators. Native übergibt den Haus-Slot des Gewittersturms (`0x00A9FACC`) — leer ohne aktiven Sturm —, sodass Gebäudeabschüsse weder Punkte noch einen Zähler zerstörter Gebäude erreichten.
