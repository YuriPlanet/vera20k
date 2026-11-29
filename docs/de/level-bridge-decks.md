---
layout: default
title: "Ebene Hochbrückendecks"
lang: de
---

# Ebene Hochbrückendecks <a id="level-high-bridge-decks"></a>

[English](../level-bridge-decks.md) · [简体中文](../zh-CN/level-bridge-decks.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein VERA-Unterschied zum Originalspiel, für jede Karte. Eine hohe Brücke behält über ihre gesamte Spannweite eine Deckhöhe bei, sodass sie geneigtes oder geneigtes Gelände überqueren kann. Auf einer Karte, deren Brücken über flachem Boden stehen, was auf jeder Karte des Originalspiels der Fall ist, ändert sich nichts.

## Was das Original macht <a id="what-the-original-does"></a>

Das Original hat keine eigene Deckhöhe. Ein Objekt auf einer Brücke steht am Boden unter seiner eigenen Zelle plus vier Ebenen (`ObjectClass::SetHeight`, `0x005F5FA0`). Auf flachem Boden, der ein ebenes Deck ergibt. Auf unebenem Boden gilt Folgendes nicht:

- ein Fahrzeug, das eine Senke überquert, sinkt unter die gezogene Brücke;
- ein Gefälle unter der Spannweite kippt das Fahrzeug;
- Ringe bewegen und Ordnungslinien landen auf dem Boden unter dem Deck;
- Ein hohes Brückenstück auf einer geneigten Zelle wird abgelehnt, wenn die Karte geladen wird (das Neigungstor in Overlay Mark, `0x005FC5CD`), wodurch ein Loch in der Brücke entsteht.

Kartographen halten daher den Boden unter einer hohen Brücke flach.

## Was VERA macht <a id="what-vera-does"></a>

Wenn eine Karte geladen wird, entspricht jede Reihe von Hochbrückenteilen in einer Linie, ob Beton oder Holz, einer Spannweite, und die Spannweite erhält eine Deckebene:

- die Höhe seiner Brückenkopfplättchen, das untere, wenn beide Enden gefunden werden;
- die Höhe des einen Brückenkopfes, der gefunden wird, während der andere nicht gefunden wird;
- andernfalls das untere Ende des eigenen Bodens der Spannweite plus vier Ebenen.

Der Füllstand wird in den Brückenzellen der Spanne gespeichert. Wegfindung, Bewegung, Waffenhöhen und -reichweiten, das Bild und der Schatten der Brücke, Klicks auf die Brücke, Befehlslinien und Bewegungsringe – all das ist zu lesen. Ein Fahrzeug auf der Spannweite bleibt eben. Einheiten unter der Spannweite folgen wie zuvor dem Boden.

Eine Spanne kann über einem Gefälle stehen, das das Original verweigern würde.

Das Niveau wird beim Einsetzen der Brücke erfasst und danach beibehalten: Wenn sich der Boden unter einer stehenden Brücke später ändert, bleibt die Fahrbahnplatte dort, wo sie war. Ein zerstörtes Segment, das wieder aufgebaut wird, kommt auf die gleiche Ebene zurück.

## Für Kartographen <a id="for-mapmakers"></a>

Verlegen Sie die Brücke wie gewohnt: eine gerade Strecke aus hohen Brückenstücken zwischen zwei Brückenköpfen. Der Boden unter dem Lauf kann unter dem Deck abfallen oder abfallen, und Einheiten können auf diesem Boden darunter hindurchgehen.

Was immer noch nicht möglich ist:

- zwei Brücken, die sich kreuzen oder übereinander gestapelt sind: Eine Zelle enthält ein Brückenstück auf einer Höhe;
- Aus dem gleichen Grund führt eine niedrige Brücke unter einer hohen Brücke hindurch. Bauen Sie stattdessen einen Landstreifen unter der Hochbrücke.

Eine Karte, die auf einem Level-Deck über unebenem Boden basiert, spielt im Originalspiel und in VERA-Versionen vor dieser Änderung falsch.

## Online-Spiel <a id="online-play"></a>

Der Multiplayer-Regelüberblick enthält eine Version, die durch diese Änderung auf `v2` (`ProcessAssets::multiplayer_rules_digest`) angehoben wurde. Ein Spiel vor der Änderung und ein Spiel vor der Änderung sind sich in den Regeln nicht einig, sodass die Regelkompatibilitätsprüfung sie davon abhält, gemeinsam ein Spiel zu beginnen.

## Mit den Originalkarten verglichen <a id="checked-against-the-original-maps"></a>

Jede Einzelhandelskarte mit hohen Brücken wurde geladen und jede Brückenzelle verglichen: Alle 12.324 Zellen auf den 74 Karten erhalten die Deckebene, die die ursprüngliche Regel vorgibt.
