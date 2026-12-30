---
layout: default
title: "Phobos-Dropship-Beladung"
lang: de
---

# Phobos-Dropship-Beladung

Diese Seite beschreibt **FS-21**s Phobos-Dropship-Beladung,
[Phobos-Pull-Request 2270](https://github.com/Phobos-developers/Phobos/pull/2270),
Commit `1f10a34`. Dieser Pull-Request ist noch **nicht** in Phobos
zusammengeführt, seine Schlüssel können sich dort also noch ändern.

VERA20Ks eigene Portierung der [Dropship-Beladung](../en/dropship-loadout.md)
(Bildschirm und Auslieferung aus Tiberian Sun) erledigt die Arbeit; diese Seite
listet die Phobos-Schlüssel darüber auf. Jeder `DropshipLoadout.*`-Schlüssel im
`[Basic]` einer Karte schaltet [Phobos](phobos.md) für diese Partie ein, und die
Schlüssel wirken nur, solange Phobos aktiv ist.

## Portierte Schlüssel

Diese stehen im `[Basic]` der Karte oder im eigenen Abschnitt eines Landes (in
den Regeln oder der Karte) für dessen Spieler; der Schlüssel eines Landes geht
dem aus `[Basic]` vor.

| Schlüssel | Standard | Bedeutung |
| --- | --- | --- |
| `DropshipLoadout.StartingDropships` | das native `StartingDropships` | Dropships, 0 bis 3 in VERA20K. |
| `DropshipLoadout.Money` | `-1` | `0` oder mehr: ein Budget nur für die Beladung. Negativ: das eigene Geld des Hauses. |
| `DropshipLoadout.CostMultiplier` | `1.0` | Jeder Preis auf dem Bildschirm wird multipliziert und gerundet; negativ zählt als 0. |
| `DropshipLoadout.OpenAtStart` | `yes` | `no` verhindert, dass sich der Bildschirm vor dem ersten Frame öffnet. |
| `DropshipLoadout.AddUnusedMoneyToPlayer` | `no` | `yes`: Was von einem getrennten Budget übrig bleibt, geht beim Annehmen der Beladung an das Haus. |

```ini
[Americans]
DropshipLoadout.Money=4000
DropshipLoadout.CostMultiplier=0.8
DropshipLoadout.AddUnusedMoneyToPlayer=yes
```

## Trigger-Aktion 901, Dropship-Beladungstransport erstellen

```ini
ID=1,901,1,[TeamType],[DropshipIndex],[OverwriteOwner],[OwnerIndex],[PersistentCargo],A
```

Das Team des TeamType kommt am eigenen Wegpunkt des TeamType mit der Beladung
des Dropships `DropshipIndex` (0-basiert) des Hauses des Teams an. Mit
`PersistentCargo=1` bleibt diese Beladung erhalten und die Aktion kann sie
erneut bringen; andernfalls wird sie geleert. Ein leeres oder fehlendes
Dropship bringt nichts. Die Aktion läuft nur in Kampagnen- und
Gefechtspartien, es sei denn VERA20Ks
[`DropshipDelivery=Trigger`](../en/dropship-loadout.md#how-the-loadout-arrives)
schaltet sie für jede Partie ein.

Mit `OverwriteOwner=1` benennt `OwnerIndex` das Haus, dem das Team und sein
Träger angehören: einen Mehrspielerplatz (`<Player @ A>` und höher) oder einen
Länderindex. Die Fracht bleibt die des Beladehauses. Ein Index, der kein Haus
benennt, bringt nichts und behält die Fracht. Der `VeteranLevel` des TeamType
gilt für die Fracht wie für jedes Mitglied des Teams.

In VERA20K ist der Träger die Task Force des TeamType, die genau eine
Dropship-Klasse enthalten muss (ein `IsDropship=yes`-Flugzeug oder `DSHP`), wie
bei der Tiberian-Sun-Auslieferung.

## Ziehen und Ablegen

Drag and Drop, Frames, Tooltip, Titel, Pilot und Zeilenlichter des Bildschirms
folgen PR 2270 in jeder Partie, mit oder ohne Phobos-Schlüssel
([Dropship-Beladung](../en/dropship-loadout.md)). Ein eigenes `UIDescription=`
einer Einheit, ein Phobos-Schlüssel, der Phobos einschaltet, fügt seinen Text
dem Tooltip hinzu.

## Nicht unter ihren Phobos-Namen gelesen

Pull-Request 2270 ist nicht zusammengeführt, daher liest VERA20K nur die obigen
Schlüssel unter Phobos' Namen. Der Rest dessen, was zu Beginn einer Partie in
eine Beladung passt, funktioniert jetzt unter
[VERA-Namen](../en/dropship-loadout.md#vera-keys): die Träger und ihr
Größenlimit, die festen und anfänglichen Einheiten, die eigenen
Einheitenlisten eines Landes sowie die Grafik-, Positions-, Paletten-, Theme-,
EVA- und Sound-Schlüssel. Diese haben keinen VERA-Namen:

- Die Superwaffen-Schlüssel und `RememberPurchasedCargo`.
- Trigger-Aktion 900 (Dropship-Ladefenster öffnen) und das Öffnen des
  Bildschirms während einer Mission.
- `AllowableUnitsN`-Listen.
- PCX-Bilder für Pfeile, Titel, Pilotlicht und Zeilenlichter (ein
  PCX-Hintergrund funktioniert).

Ein Preis unterscheidet sich:

- Phobos bepreist Cameo-Grafiken mit den tatsächlichen Kosten des Hauses
  (`GetActualCost`); VERA20K multipliziert die rohen `Cost=`.

## Danksagung

- **FS-21**: die Phobos-Dropship-Beladung
  ([PR 2270](https://github.com/Phobos-developers/Phobos/pull/2270), Commit
  `1f10a34`).
