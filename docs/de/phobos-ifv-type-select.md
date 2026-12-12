---
layout: default
title: "IFV-Typauswahl nach Modus"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos optional: IFV-Typauswahl nach Modus

Jeder VERA20K-Build enthält diese Erweiterung; sie wird mit dem
Phobos-Schalter aktiv. Sie erweitert Ares `GroupAs` um eine zweite Gruppe für
den aktuellen Waffenmodus eines `Gunner=yes`-Fahrzeugs. Damit kann `T` IFVs
verschiedener Modi getrennt lassen, statt alle Modi desselben Typs zusammen
auszuwählen.

```ini
[General]
TypeSelectUseIFVMode=false       ; Boolean, Standard false

[VEHICLETYPE]
WeaponGroupAsN=                  ; String, N ist der 1-basierte Waffenmodus
                                 ; Standard N, wenn beide Schalter an sind, sonst 0

[Phobos]
TypeSelectUseIFVMode=yes         ; Boolean, Standard yes (RA2MD.INI, Client-Teil)
```

`TypeSelectUseIFVMode` hat zwei Hälften: `[General]` ist der Regelschalter
(Standard no), `[Phobos]` der Client-Schalter des Spielers (Standard yes). Nur
wenn beide an sind, verwendet ein Modus ohne eigenen Eintrag seine Modusnummer
als Gruppe; sonst teilen alle unbenannten Modi die Gruppe `0`. Ein eingetragenes
`WeaponGroupAsN` hat in beiden Fällen Vorrang, getrennte Labels trennen die
Modi also immer. Der Client-Schalter ist eine lokale Eingabe und geht nicht in
den Mehrspieler-Regel-Digest ein.

`WeaponGroupAsN` wird nur für einen `Gunner=yes`-Typ nach `WeaponCount`
gelesen. `N` ist 1-basiert: `WeaponGroupAs1` gehört zu Modus 0,
`WeaponGroupAs2` zu Modus 1. Ein fehlendes oder leeres Label fällt auf den
Standard zurück; Labels werden wie bei Phobos nach 31 Byte abgeschnitten.

Bei der Auswahl liefern die gewählten oder im Rahmen erfassten Gunner ihre
aktuellen Modusgruppen. Ein Gunner-Kandidat muss zusätzlich zum Ares-`GroupAs`-
Schlüssel eine dieser Gruppen treffen. Die Modusgruppen gehören zur gesamten
Auswahl, nicht zu einer einzelnen Basis-`GroupAs`-Gruppe: Ein Kandidat aus einer
anderen Familie wird aufgenommen, wenn seine Modusgruppe in dieser Menge liegt,
wie bei Phobos' `IFVGroups`. Ein Nicht-Gunner-Kandidat wird von dieser Ebene
nicht gefiltert. Dieselbe Prüfung gilt für `T`-Tippen, Klick, Rahmen und VERA's
Rechtsklick-Doppelklick.

Das Merkmal braucht Ares: Ist `RuleSet::ares()` aus, bleibt die exakte
Retail-Typauswahl, und `WeaponGroupAsN` trennt nichts. Bei ausgeschaltetem
Phobos-Schalter haben die Schlüssel keine Wirkung.

## Native Stellen

Phobos springt bei `0x00732C30` auf `TechnoClass_IDMatches`
(`src/Misc/Selection.cpp`, `DEFINE_FUNCTION_JUMP(LJMP, 0x732C30, ...)`): Der
Kandidat vergleicht zuerst Ares' `GetSelectionGroupID` und dann, als Gunner mit
nicht-leerer `IFVGroups`, `TechnoTypeExt::GetGunnerID(CurrentWeaponNumber)`.
Dieselbe Funktion ersetzt `Tactical_MakeFilteredSelection` bei `0x004ABCEB`
und `0x006D9FF0`.

`TechnoTypeExt::GetGunnerID` liefert ein nicht-leeres `WeaponGroupAs[idx]`,
sonst `idx + 1`, wenn beide Schalter an sind, und `0`, wenn einer aus ist.
`TechnoTypeExt::LoadFromINIFile` passt den Vektor nur bei einem Gunner an
`WeaponCount` an und liest `WeaponGroupAs1..N` der Reihe nach. VERA hält diese
Werte in `GunnerTurrets` und baut sie beim Laden aus dem gespeicherten
zusammengeführten Regeltext neu auf; das Snapshot-Drahtformat bleibt gleich.
