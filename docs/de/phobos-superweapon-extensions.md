---
layout: default
title: "Phobos-Superwaffen-Erweiterungen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos-Superwaffen-Erweiterungen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Jeder VERA20K-Build enthält diese Funktionen; sie sind inaktiv, bis Phobos gespielt wird.
Schlüssel und Standardwerte folgen der Phobos-Superwaffendokumentation.

## Verfügbarkeit und Zielbeeinflussung

- `SW.AllowPlayer` / `SW.AllowAI` und `SW.TechLevel` legen fest, ob ein Haus die Superwaffe nutzen darf.
- `SW.Shots` begrenzt die Zahl erfolgreicher Starts je Haus (negative Werte: unbegrenzt); ist das
  Limit erreicht, meldet die Verfügbarkeitsabfrage nicht verfügbar.
- `SW.AuxTechnos` / `SW.NegTechnos` prüfen vorhandene und in Limbo befindliche Technos;
  LimboDelivery-Gebäude zählen mit.
- `SW.Designators`, `SW.Inhibitors`, `SW.AnyDesignator`, `SW.AnyInhibitor` sowie TechnoType-
  `DesignatorRange` / `InhibitorRange` beschränken das Zielen; ohne Radius gilt `Sight`.
  Die Radius-Lesevorgänge laufen auch ohne Ares; gemeinsame Ares-Schlüsselnamen schalten keinen Schalter allein.

## Limbo-Auslieferung, Abfeuereffekte und verknüpfte Superwaffen

- `LimboDelivery.Types`, `.IDs`, `.RollChances`, `.RandomWeightsN` erzeugen verfolgte virtuelle Gebäude
  (Baulimit, Voraussetzungen, Hilfsanbieter und Ladungsprüfung werden aktualisiert); sie haben keine Kartenentität.
  Virtuelle Gebäude liefern Fabriken-Kostenfaktoren, Erzaufbereiter-Boni, die Spionagesatelliten-Quelle,
  Voraussetzungen und `BuildLimit=`-Zählungen; in Ares-Spielen zählen sie für `KeepAlive`-Überlebensprüfungen
  und Ares-Triggerereignisse.
- `LimboKill.AffectsHouse`, `.IDs`, `.Counts` entfernen verfolgte virtuelle Gebäude. Das ältere
  `LimboKill.Affected` ist ein Kompatibilitätsalias für `LimboKill.AffectsHouse`; letzteres gewinnt.
- `SW.Next` mit `.RealLaunch`, `.IgnoreInhibitors`, `.IgnoreDesignators`, `.RollChances`,
  `.RandomWeightsN` feuert weitere Superwaffen auf dasselbe Ziel.
- `SW.Link` mit `.Grant`, `.Ready`, `.Reset`, `.RollChances`, `.RandomWeightsN` verknüpft Superwaffen;
  `SW.InitialReady` gilt für neu gewährte Einmalsuperwaffen.
- `Message.LinkedSWAcquired` / `EVA.LinkedSWAcquired` benachrichtigen das auslösende Haus.

## Zielwaffen und Umwandlung

- `Detonate.Weapon`, `Detonate.Warhead`, `Detonate.Damage`, `Detonate.AtFirer` und
  `Detonate.Warhead.Full` nutzen den vollständigen Waffen-/Sprengkopf-Detonationspfad am Aufschlagpunkt:
  `Detonate.Weapon` läuft über die Waffendetonation (inklusive Flugbahn/Waffendarstellung und
  Sprengkopfeffekten), und `Detonate.AtFirer` bevorzugt die Koordinaten des auslösenden Gebäudes.
  Ohne Auslösergebäude detoniert es bei `(0,0)` gemäß dem aktuellen Phobos-Quelltext
  (`CoordStruct::Empty`); die ältere chinesische Dokumentation ("ohne Auslöser keine Freisetzung")
  widerspricht diesem Quelltext. Ein unbekannter `Detonate.Weapon` wird als null behandelt und fällt
  auf `Detonate.Warhead` zurück (`Detonate.Warhead.Full` wählt die vollständige Sprengkopfdetonation
  oder `DamageArea`).
- `ConvertN.From`, `ConvertN.To`, `ConvertN.AffectsHouse`, `Convert.ResetValues` wandeln Infanterie,
  Fahrzeuge und Flugzeuge um. Die Standard-Hausmaske ist `owner` (`team` in der chinesischen Doku ist eine
  veraltete Übersetzung; aktueller Phobos-Quelltext und englische Doku verwenden `owner`). Insassen in
  Transportern und Gebäudebesatzungen (die `FootClass`-Einheiten in `InfantryAbsorb`/`UnitAbsorb`-Behältern)
  werden mit umgewandelt, ihre gespeicherten Frachtgrößen und Transportbehälter werden aktualisiert; Gebäude
  selbst werden nicht umgewandelt. `Convert.AffectedHouses` ist der veraltete Alias; `Convert.AffectsHouse`
  überschreibt ihn, wenn vorhanden.

## Weitere Schlüssel

- `[General] AISuperWeaponDelay` überschreibt die KI-Prüfverzögerung je Haus-Timer; Werte <= 0 prüfen jeden Frame.
- `TabIndex` legt das Superwaffen-Cameo auf die Gebäude-, Verteidigungs-, Infanterie- oder Fahrzeugleiste.
- `EMPulse.WeaponIndex` wählt den Waffenslot für EMP-Kanonengebäude; ein negativer Wert führt `SelectWeapon`
  gegen das EMP-Ziel aus. `EMPulse.SuspendOthers` setzt andere EMP-Superwaffen bis zum Abschluss des Schusses
  aus; stirbt das auslösende Gebäude vorher oder feuert nicht mehr, räumt der nächste Haus-Superwaffen-Update
  die ausgesetzten Einträge auf und stellt sie wieder her.
- `Message.Activated.Owner/Allies/Enemies` und `EVA.Activated.Owner/Allies/Enemies` senden Texte und EVA
  getrennt an Auslöser, Verbündete und Gegner. Erfolgreiche Starts über den Engine-Pfad lösen zusätzlich die
  Ares-Triggerereignisse 77 (Launch) und 75 (Activated) aus.
- Die neuen Hauszustands-, virtuelle-Gebäude- und Superwaffen-Schusszähler-Felder sind in der
  Snapshot-Layout-Migrationsgeschichte (`8C9A1BA7`) eingetragen; ältere Spielstände migrieren normal.

## Bekannte Grenzen

- Virtuelle LimboDelivery-Gebäude bilden weiterhin nicht jeden Upstream-LimboCreate-Nebeneffekt nach:
  `ConYards`/`SecretLabs`-Listen, `PowerPlantEnhancer`, `AutoDeath` virtueller Objekte, `RecheckPower`
  und Aufdeckungs-Nebeneffekte sind nicht modelliert. Die dokumentierten Anbieter (Kostenfaktoren,
  Raffinerie-Bonus, Spionagesatellit, KeepAlive, Voraussetzungen/Baulimit und Superwaffen-Verfügbarkeit)
  sind umgesetzt.
- `KeepAlive` folgt Phobos' Haken in die Ares-Überlebensprüfung und zählt nur in Ares-Spielen mit aktiviertem Phobos.
