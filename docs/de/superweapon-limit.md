---
layout: default
title: "Superwaffenlimit"
lang: de
---

# Superwaffenlimit <a id="superweapon-limit"></a>

[English](../superweapon-limit.md) · [简体中文](../zh-CN/superweapon-limit.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Jede Superwaffe kann bis zu einem von Ihnen gewählten Limit von 2 bis 20 aufgebaut werden, und jedes Gebäude lädt seinen eigenen Schuss auf. Bei einem Limit von zehn laden zehn Nuklearraketensilos jeweils zehn Raketen mit einem eigenen Timer auf. Es ist standardmäßig deaktiviert. Drücken Sie im Scharmützel-Bildschirm **Spieloptionen** und verschieben Sie **Superwaffenlimit** vom linken Ende; jedes spätere Spiel spielt es. Ein LAN- oder Online-Raum spielt die Einstellungen seines Gastgebers ab, die der Gastgeber auf dem Schieberegler „Spieloptionen“ des Raums ändern kann. Beim Speichern bleiben die Regeln erhalten, mit denen es begonnen wurde. Quick Match spielt das Originalspiel, ohne es. Wie Terrain Deformation reicht das Setting auch für Kampagnenmissionen aus.

Die Seitenleiste enthält eine Schaltfläche für jede Superwaffe. Bei einem Abschuss wird der erste geladene Schuss verwendet, und der Knopf ist sofort wieder einsatzbereit, während ein weiterer Schuss geladen wird. Wenn mehr als ein Schuss geladen ist, zeigt die Schaltfläche in der oberen rechten Ecke die Anzahl an. Für jeden Schuss wird die volle Ladezeit benötigt, und bei geringer Leistung werden alle gespeichert. Durch den Verlust eines Gebäudes geht die eigene Ladung dieses Gebäudes verloren; Wenn es diejenige war, die in der Seitenleiste gezählt wird, wird die vollste verbleibende Ladung an ihre Stelle gesetzt. Ein Spion in einem Superwaffengebäude kostet einen geladenen Schuss, nicht alle. In schneller Folge abgefeuerte Atomraketen verlassen verschiedene Silos, wobei jede Rakete ihr eigenes Ziel ansteuert. Die Ladeanimationen jedes Gebäudes folgen einem eigenen Timer, sodass von zwanzig Silos nur diejenigen geöffnet werden, die fast fertig sind, und nur das, das geschossen hat, schließt.

**Timer für den Bau von Superwaffen** zeichnen die gleichen Informationen über den Gebäuden selbst: Jeder Anbieter in Sichtweite zeigt die Countdowns der von ihm bereitgestellten Superwaffen in den Minuten und Sekunden an, die die Timer-Liste verwendet, sodass sowohl die nächste als auch die gerade abgefeuerte Waffe auf einen Blick sichtbar sind.

Es handelt sich um einen Hotkey, nicht um ein Optionsfeld: **Strg+Alt+T** zeigt und verbirgt ihn, und die Taste kann auf der Tastaturseite der Optionen unter VERAs eigener Kategorie neu verknüpft werden. Die Auswahl wird in [VERA] SuperweaponBuildingTimers= gespeichert, wodurch jedes Szenario auch seinen Startstatus erhält (aus, sofern nicht anders angegeben).

Jede Zeile lautet `<name> <time>`, wobei `<name>` der `UIName=`-Text der Superwaffe ist. Ein `*` vor dem Namen markiert eine Superwaffe, die jedes Gebäude einzeln auflädt – die Schüsse pro Gebäude des Superwaffenlimits –, also zeigen zwanzig Silos zwanzig verschiedene Countdowns an, jeweils über dem Silo, in dem sie sich befindet. Eine Superwaffe ohne Stern ist die einzige gemeinsame Ladung des Hauses, wie es der Machtschild eines Kampflabors oder der Paradrop, das Spionageflugzeug oder die psychische Enthüllung eines Radars ist; Jeder Anbieter davon zeigt die gleiche Nummer an, da alle auf den gleichen Timer zeigen. Ein Gebäude, das mehrere Superwaffen bietet, stapelt eine Zeile pro Superwaffe in der Befehl seines Typs (`SuperWeapon=`, `SuperWeapon2=`, dann Ares' `SuperWeapons=`).

Jedes Haus ist gezeichnet, auch die Feinde: Ein feindlicher Silo, der herunterzählt, zeigt an, dass ein Angriff bevorsteht, und jede Linie erhält die eigene Farbe ihres Gebäudes, sodass sichtbar bleibt, wer sie ist. Ein Feind zieht ohnehin nur die Superwaffen, die seine Timer-Liste zieht – ein Zuschuss mit `SW.ShowTimer=no` (ein Paradrop eines Radars, ein Machtschild eines Battle Labs) behält keine rechte Linie, und eine Linie über dem Gebäude würde eine Fähigkeit durchsickern lassen, die der Spieler sonst nicht lesen könnte – während die eigenen Anbieter des Spielers und die seiner Verbündeten alles ziehen. Einer unter dem Leichentuch zieht keine – ein Timer dort würde ein Silo verraten, das die Erkundung nicht gefunden hat. Die Beschriftungen werden für jede Struktur gezeichnet, die der Rahmen beibehält, unabhängig davon, ob der Gebäudekörper in diesem Rahmen geplant wurde oder nicht, und die Countdowns werden mit dem Rahmen erfasst und nicht während des Zeichnens aus der Simulation gelesen, sodass ein Countdown weder ausblendet noch mit der Timerliste übereinstimmt. Es handelt sich lediglich um eine Anzeigeeinstellung: Sie ändert nichts am Spiel und erfordert keine Vereinbarung zwischen den Spielern.

## Regelschlüssel <a id="rules-keys"></a>

Die Einstellung schaltet diese Schlüssel für jedes Gebäude in `[BuildingTypes]` ein, das `SuperWeapon=` oder `SuperWeapon2=` und einen `BuildLimit=` von mindestens 1 und unter dem Grenzwert hat; `BuildLimit=` wird zur Grenze. `[VERA] SuperweaponLimit=` in VERA.INI behält es bei, 0 für aus. In den Einzelhandelsregeln sind dies die sechs Superwaffen: das Atomraketensilo, der Eiserne Vorhang, das Wetterkontrollgerät, die Chronosphäre, der psychische Dominator und der genetische Mutator. Kampflabore, Radare und andere Gebäude, die eine Superwaffe liefern, haben keine Begrenzung, sodass sie die einzige Ladung des Hauses behalten. Ein Mod oder eine Karte kann die Tasten ebenfalls mit beliebiger Begrenzung festlegen, und eine Karte kann sie für ihr eigenes Spiel ausschalten:

```ini
[NAMISL]
BuildLimit=10
SuperWeaponPerBuilding=yes   ; default no
```

Mit `SuperWeaponPerBuilding=yes` lädt jedes Hausgebäude dieses Typs seinen eigenen Schuss der Superwaffen auf, die es gibt. gamemd behält eine Ladung pro Superwaffe, unabhängig davon, wie viele Gebäude sie bieten, was immer noch ein Gebäude ohne Schlüssel erhält. Der Timer der Superwaffe lädt den Schuss des ersten Gebäudes auf, und VERA hält die anderen daneben, jeweils mit dem Gebäude, das sie auflädt, und zählt sie in jedem Frame herunter, während die Superwaffe gewährt wird und nicht in der Warteschleife. Bei einem Abschuss wird die Aufnahme des Gebäudes, das abgefeuert wurde, erneut gestartet und der Timer der Seitenleiste wird an die Ladung übergeben, die am nächsten an der Bereitschaft ist, wodurch die verbleibenden Frames beibehalten werden. Jedes andere Gebäude zählt weiter. Eine Superwaffe mit `ManualControl=`, `UseChargeDrain=` oder `PostClick=` oder eine, die ein Auslöser oder Spion einmal gewährt, hat nie mehr als eine Ladung.

Ein Start von einem `NukeSilo=` Gebäude mit dem Schlüssel verlässt das Silo, dessen Ladung der Bereitschaftsschuss des Hauses ist (derjenige, dessen `SuperAnim` geöffnet wurde), fällt zurück zum am stärksten geladenen inaktiven Silo und gibt diesem Silo sein eigenes Ziel; GameMDs erstes Silo weist auf das einzige Atomwaffenziel des Hauses hin. Ein Reset, wie zum Beispiel bei einem Spion, startet eine Ladung neu, genau wie bei einem Start.

Die zusätzlichen Ladungen und Siloziele werden mit dem Spiel gespeichert und sind Teil des Simulations-Hashs. Ohne den Schlüssel läuft das Spiel wie gamemd: keine zusätzlichen Gebühren, kein zusätzlicher Status im Hash und die gleichen zufälligen Ziehungen.

Noch nicht abgedeckt: Ein Gebäude, das ausgeschaltet ist oder unter EMP steht, lädt weiterhin seinen eigenen Schuss auf, während einem anderen Gebäude die Superwaffe gewährt bleibt; mit Ares nutzt der eigene Atomwaffenstart immer noch ein Silo; In der Seitenleiste der Phobos-Superwaffe wird keine Zählung angezeigt. und die Computerspieler bauen ihre Basis anhand ihrer eigenen Listen auf, sodass sie selten mehr als jeweils eine davon erstellen.
