---
layout: default
title: "Geländeverformung"
lang: de
---

# Geländeverformung <a id="terrain-deformation"></a>

[English](../terrain-deformation.md) · [简体中文](../zh-CN/terrain-deformation.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Explosionen können den Boden beschädigen, wie bei Tiberian Sun. Es ist standardmäßig deaktiviert. Drücken Sie im Gefechtsbildschirm **Spieloptionen** und aktivieren Sie **Geländeverformung**; Jedes spätere Spiel spielt es, und eine Atombombe hinterlässt dann auch einen Krater. Ein LAN- oder Online-Raum spielt die Einstellungen seines Gastgebers ab, die der Gastgeber in den Spieloptionen des Raums ändern kann, und beim Speichern bleiben die Regeln erhalten, mit denen er gestartet wurde. Quick Match spielt das Originalspiel, ohne es.

Die Box schaltet sich bei jedem neuen Spiel `TerrainDeformation=` ein. Ein Mod oder eine Karte kann diese Schlüssel ebenfalls festlegen, und eine Karte kann die Verformung für ihr eigenes Spiel ausschalten:

```ini
[CombatDamage]
TerrainDeformation=yes   ; default no
DeformLowestLevel=-4     ; the lowest Level a dent digs to, default -4

[General]
CraterLevel=1            ; how many dents a landing meteor makes, default 4; retail sets 1
```

gamemd liest immer noch die `Deform=` und `DeformThreshhold=` jedes Sprengkopfes, verwendet sie jedoch nie. Sobald dies aktiviert ist, beulen die einzelnen Sprengköpfe, die sie auslösen (HE, V3WH, DMISLWH, CMISLWH, ARTYHE, SCHOPWH, ORCAHE und IonCannonWH), den Boden. Der `NUKE` Sprengkopf der Atomrakete setzt keines von beiden, daher gibt die Box auch `Deform=100%` und VERAs `DeformDepth=3` und `DeformRadius=10` an, jeweils sofern die Regeln dies nicht bereits festlegen. Geben Sie ihnen allein mit dem Regelschlüssel selbst Folgendes:

```ini
[NUKE]
Deform=100%
DeformDepth=3    ; levels the middle of a crater sinks, default 1
DeformRadius=10  ; cells around the hit cell that sink, default 0
```

Wenn die Option ausgeschaltet ist, wird keine zusätzliche zufällige Ziehung ausgegeben, es werden keine zusätzlichen Kacheln geladen, dem gespeicherten Spiel oder seinen Prüfungen wird nichts hinzugefügt und Zonen lesen Zellenebenen wie gamemd.

## Wie eine Delle entsteht <a id="how-a-dent-forms"></a>

Mit den Standardtasten ist Tiberian Sun: Firestorm (Firestorm 2.0, `GAME.EXE`) eine Delle.

**Der Wurf** (Firestorm 2.0 0x46006B, in seinem Explosionsschaden nach dem Explosiv-Overlay-Zweig). Eine Explosion, deren Schaden über `DeformThreshhold=` liegt, benötigt einen Szenario-Ziehvorgang von `Random_Pick(0, 99)` und verbeult ihre Zelle, wenn der Schaden unter `damage * Deform` liegt, mit `Deform` als Bruchteil (eine Ionenkanonenexplosion mit `Deform=100%` tut dies immer). Die Höhe der Explosion spielt keine Rolle: Eine hoch in der Luft befindliche Explosion verbeult auch den Boden darunter. Erst nach der Auslosung lässt eine Explosion auf oder über dem Deck einer hohen Brücke den Boden unter der Brücke in Ruhe.

Feuersturm verursachte auch großflächigen Schaden (Feuersturm 2.0 0x460440), einmal für die mittlere Zelle und noch einmal in der Explosion jeder Zelle um sie herum. Dies wurde für ein sterbendes Objekt mit `Explodes=`, für das Tiberium eines sterbenden Erntearbeiters und für eine Atombombe verwendet, deren Explosionsanimation nicht erstellt werden konnte. Yuri's Revenge behält diese Funktion (`0x0048A700`) ohne den Wurf bei, und nichts nennt sie. Stattdessen explodieren dieselben drei Explosionen einmal: Ein sterbendes `Explodes=` Objekt feuert seine Todeswaffe ab, das Tiberium eines Sammlers bewirkt nichts (Ares fügt eine Explosion hinzu) und der Rückfall der Atombombe ist eine gewöhnliche Explosion. Jede dieser Explosionen würfelt einmal, wie oben.

**Meteore** (Firestorm 2.0 0x4151B1 und 0x65E58D). Ein landender Meteor, ein Cartoon- oder ein Voxel-Meteor, der sich nicht auf einem Brückendeck befindet, verbeult seine Landezelle, wenn `CraterLevel=` nicht 0 ist; Einzelhandel setzt 1. Oberhalb von 1 verbeult es auch die vier Felder diagonal dazu, über 2 alle acht Felder um es herum und über 3 seine Landezelle ein zweites Mal.

**Die Delle** (Firestorm 2.0 0x51E950). Wenn die Zelle und alle acht Zellen um sie herum auf der Karte liegen, wählt eine Szenario-Ziehung `Random_Pick(0, 3)` eine Ecke der Zelle aus, und diese Ecke sinkt um eine Ebene. Fünf Frames später sinken auch die anderen drei Ecken (0x51EA50). Es gibt einen solchen Warteschritt: Eine spätere Delle ersetzt ihn, sodass von den Dellen eines Meteors nur der zweite Schritt des letzten kommt.

**Sinkende Ecken** (0x5F9AB0). Die Ecken innerhalb von 14 Zellen der verbeulten Zelle werden gelesen. Eine Ecke senkt eine Ebene ab, und jede Ecke um sie herum, die mehr als eine Ebene höher wäre, sinkt mit, sodass kein Gefälle steiler ist als eine Ebene pro Zelle. Eine Ecke bleibt dort, wo sie ist, wenn das Absinken dazu führen würde, dass sie unter `DeformLowestLevel=` fällt oder sie über Level 12 bleibt. Wenn eine Ecke, die bewegt werden muss, dies nicht kann, ändert sich überhaupt nichts. Der Boden von Yuri's Revenge kann Level 14 erreichen, und VERA behält die Spitze von Firestorm: Eine Ecke auf Level 14 bleibt dort, wo sie ist. Dann wird jede Zelle mit einer Ecke, die sich bewegt hat oder versucht hat, neu geschrieben: ihr Niveau, ihre Neigung und die durchsichtige Kachel oder Rampe des Theaters, der Fleck ist verschwunden, und jedes Fahrzeug und jeder Soldat darauf ist wieder auf den Boden zurückgefallen, diejenigen, die die Explosion gerade auch getötet hat.

**Welche Zellen können sich ändern** (0x5F83D0). Eine Zelle auf der Karte mit einer `Morphable=`-Kachel (freies Gelände und ihre Rampen), keine Überlagerung (Mauern, Erz, Brücken), kein Gebäude, Baum oder anderes Objekt außer Fahrzeugen und Soldaten, nichts auf einer Brücke darüber und keine Brücke darüber oder über die Zelle nördlich oder westlich davon.

Der Rest der Delle ist VERAs:

- Der Boden von Firestorm ist Level 0, wo der Großteil des YR-Bodens liegt, also ist VERAs Boden `DeformLowestLevel=`, Standard -4; Eine Karte, die 0 setzt, erhält Firestorm. Auf dem Boden entsteht immer noch eine Delle, wie in Firestorm: Die ausgewählte Ecke bleibt, aber die Zellen um sie herum werden wie oben neu geschrieben, der Warteschritt füllt sich und fünf Frames später werden auch die Zellen um die anderen drei Ecken herum neu geschrieben.
- VERA behält jede Zelle, die eine Brücke markiert hat, nicht nur die unter einer Brücke, denn durch das Neuschreiben einer Zelle würden die Markierungen der Brücke darauf gelöscht.
- Nach der Delle werden der Sand, das Pflaster und andere LAT-Bodenflächen rund um die umgeschriebenen Zellen und die Rampen daneben geglättet, so wie es der Einsturz einer Klippe tut (`MapClass::CollapseDestroyableCliff` @ `0x00581140`), sodass ihre Kunst zusammenpasst. Feuersturm hinterlässt die Fliesen so, wie die Delle sie hinterlassen hat.
- Firestorm baut sein Eckgitter über die gesamte Karte (0x5F8500) auf und füllt die Ecken innerhalb von 14 Zellen der verbeulten Zelle; Das Gitter von VERA endet dort, 14 Ecken westlich und nördlich und 15 östlich und südlich, und eine Senkung, deren Anziehungskraft diesen Rand erreicht, scheitert vollständig. So weit zieht nur der Boden, der 14 Zellen von der Delle entfernt eine Ebene pro Zelle ansteigt.

Ein breiterer oder tieferer Krater ist der von VERA. Ein Sprengkopf mit `DeformRadius=` oder `DeformDepth=` beginnt mit der Delle oben, beide Stufen gleichzeitig, und sinkt weiter nach den gleichen Eckregeln: Jede Zelle innerhalb von `DeformRadius=` Zellen um den Treffer sinkt um eine Ebene (höchstens 11, die Zellenverteilungstabelle des weitesten Explosionsspiels enthält), und Zellen näher an der Mitte weiter bis zu `DeformDepth=` Ebenen in der Mitte (höchstens 16): Ebene *k* erreicht `(radius + ½) * (depth - k + 1) / depth` Zellen, also die Krater hat Stufen. Das Absinken jeder Zelle geschieht ganz oder gar nicht, sodass sich der Krater um den Boden biegt, den er nicht graben kann, und der Krater 16 Zellen um den Treffer herum betrachtet. Kunst gibt es nur für Rampen auf ganzer Ebene, daher führt ein Rampenring rund um den Krater zurück zum Boden: Der Krater der Atombombe hat auf offenem Boden einen Durchmesser von 23 Zellen und ist so breit wie die Explosion. Wiederholte Schläge dringen tiefer und weiter ein, bis hin zu `DeformLowestLevel=`.

Ein Krater erweitert die Dellenregel, bei der sich Zellen zweimal ändern können. Was die Explosion tötet, hält den Boden nicht mehr aufrecht: Der Krater gräbt sich unter den Gebäuden, Einheiten und Bäumen, die darin sterben, während lebende Gebäude und Bäume ihre Zellen behalten und lebende Fahrzeuge und Soldaten den Boden niederdrücken. Ein Gebäude, das dort stirbt, behält seine Höhe, während sich sein Tod abspielt. Und flaches Land gräbt sich auch dann, wenn sein Feld nicht `Morphable=` ist: Freier, Straßen- und unebener Boden (Straßen, Bürgersteige, Feldfrüchte, Sand, unebenes Gras) ohne Wasser, Strand, Klippe, Eis, Tunnel oder Schiene daneben, da Ufer- und Klippenstücke solche Zellen mit flachen vermischen und eine dort eingeprägte Rampe die Kunst des Stücks beeinträchtigen würde.

Dellen und der wartende zweite Schritt sind Teil des gespeicherten Spiels und des Simulations-Hashs. Wenn der Schalter eingeschaltet ist, lädt der Atlas die freien, Rampen-, geglätteten Rampen- und LAT-Kacheln vor, die eine Delle zeichnen kann.

Boden unterhalb von Level 0 wird als signiertes Byte gespeichert, so wie es Gamemds Zellenlevel ist, und Höhen, Beleuchtung, Wegfindung und Zeichnung lesen es signiert. Der Cursor-Scan von gamemd (`0x006D6590`) stoppt eine Zeile unter dem Cursor, da sein Boden nie tiefer als flach verläuft; Sobald eine Karte unter Level 0 liegt, geht VERA weiter bis zum tiefsten Level. Die Überschwemmungsfüllungen der Zone (`MapClass__FloodFillBaseZoneScanline` @ `0x0056CB90`, `MapClass__FloodFillZoneLevelScanline` @ `0x005824A0`) lesen ihre Kopie ohne Unterschrift, sodass Ebene -1 eine 255 Ebenen hohe Klippe wäre und beim nächsten Zonenneuaufbau einen Krater aus dem Boden um sie herum abschneiden würde. Bei eingeschaltetem Schalter lesen sie auch die Unterschrift; Für jede Ebene, die eine Einzelhandelskarte enthält, stimmen beide Lesarten überein.
