---
layout: default
title: "Der Skalenmaßstab"
lang: de
---

# Der Skalenmaßstab <a id="the-scale-benchmark"></a>

[English](../scale-benchmark.md) · [简体中文](../zh-CN/scale-benchmark.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


VERA20k ist für 20.000 Einheiten und 30 Spieler ausgelegt. Dies ist der einzige Kampf, an dem der Anspruch gemessen wird, an der Zeit und den Zahlen.

```sh
export RA2_DIR="/path/to/Yuri's Revenge"
python -m tools.scale_bench            # the simulation tick, then the client frame
python -m tools.scale_bench sim        # only the simulation tick
python -m tools.scale_bench client     # only the client frame
python -m tools.scale_bench hashes     # equal state hashes across thread counts and runs
python -m tools.scale_bench sim --pools 4   # only the four-thread tick
```

## Die Schlacht <a id="the-battle"></a>

Der Kampf ist eine Karte, daher spielen der Benchmark und das Spiel dasselbe. `python -m tools.scale_map target/scale/battle30.map --size 250 --starts 30 --battle` schreibt es: die flache 500 x 500-Zellen-Match-Karte mit ihren 30 Starts, Erzen und Bäumen und in ihren eigenen `[TaskForces]`, `[ScriptTypes]`, `[TeamTypes]`, `[Tags]` und `[Triggers]` einer Armee für das Haus, das an jedem Start sitzt ([tools/scale_battle.py](../tools/scale_battle.py) sagt wie, mit den Motorfakten, auf die es sich stützt). Das Spiel lädt es wie jede Gefechtskarte.

Es wird als Offline-Gefecht zwischen einem lokalen Haus und 29 Computerhäusern gespielt, mit den Standardoptionen des Spiels und dem Startwert `0x5EED0001`:

- Das Haus jedes Starts stellt 780 Einheiten, insgesamt 23.400, in 78 Zehnergruppen auf: Schützen, andere Infanterie, Panzer und Artillerie, gemischt nach der Position des Starts im Raster, sodass die Nachbarn unterschiedliche Armeen aufstellen.
- Eine Front ist die Linie zwischen zwei benachbarten Starts, mit acht Wegpunkten, die beide Häuser patrouillieren. Die ersten Trupps landen zwischen Sekunden 8 und 14 ein paar Zellen vor ihrer Front, und jeder Trupp patrouilliert endgültig zwischen zwei Wegpunkten seiner Front. Ein Patrouillenteam greift an, was der Scan seines Anführers findet, und seine Mitglieder wählen während ihrer Bewegung selbst Ziele aus, sodass sich die beiden Häuser einer Front immer wieder treffen.
- Ein Trupp ist ein Markerteam aus einer Einheit und ein Körperteam aus den anderen neun Einheiten. Wenn der Marker stirbt, landet ein Auslöser einen neuen Marker und Körper neben dem Hausanfang und sie patrouillieren zum selben Posten. Was vom alten Körper übrig bleibt, kämpft weiter. Die Armee behält also im Durchschnitt ihre Größe bei: Sie sinkt bei Frame 1.200 auf etwa sieben Achtel und steigt wieder an.
- Die Karte legt drei Regeln fest: `[General] AINearestEnemy=yes` ([what it does](ai-nearest-enemy.md)), sodass die Computerhäuser gegeneinander und nicht nur gegen die Menschen kämpfen, und `Immune=yes` und `LegalTarget=no` auf den Bauhöfen und MCVs, sodass kein Haus besiegt wird und der Kampf nie endet.

Bei einem Durchlauf von 3.000 Bildern enthält die Karte zwischen 20.900 und 23.900 mobile Objekte. Ab Bild 500 sterben etwa 15 von ihnen und 15 kommen in jedem Bild an, etwa 1.000 Schüsse sind in der Luft und die Bilder ergeben jeweils etwa 330 Objekte, einschließlich Aufnahmen und Animationen.

`sim-bench --scenario battle` überprüft, ob der Kampf der gemeinte ist: Alle 100 Frames werden die beweglichen Objekte lebendig, verloren und hergestellt ausgegeben, und der Lauf schlägt fehl, wenn in einem gemessenen Fenster nichts verloren geht oder der Kampf unter 20.000 bewegliche Objekte fällt. Eine Änderung, die dazu führt, dass die Armeen aufhören zu kämpfen, kann nicht als schnellerer Tick durchgehen. `python -m tools.run_test_map battle` spielt die gleiche Schlacht im kleinen Format (vier Starts, 60 Einheiten pro Haus, `tests/maps/battle.map`).

## Was ist zeitgesteuert <a id="what-is-timed"></a>

Beide Programme werden mit dem `shipping`-Profil erstellt, wie veröffentlichte Spiele (`cargo build --profile shipping`; das Spiel mit `--no-default-features`).

- **Der Simulations-Tick.** `sim-bench --scenario battle` spielt 3.000 Frames im 22-ms-Schritt des Clients ab und misst jeden `SimRuntime` Frame. Die ersten 300 Frames, in denen die Armeen ankommen und sich treffen, werden weggelassen. Es gibt den Mittelwert, den Median, das 99. Perzentil und den größten Frame der anderen 2.700 an, mit jedem CPU-Thread im Worker-Pool und wiederum mit vier (`--threads 4`), den Kernen, die ein älterer PC hat.
- **Der Client-Frame.** Das Spiel selbst spielt die gleiche Karte ab dem Start eines Launchers (`vera20k -SPAWN`, [External launches](spawn.md)) mit ausgeblendetem Fenster ab und zählt die CPU-Zeit seines Hauptthreads von Frame 300 bis Frame 3.000 ([spawn test switches](../tools/spawn/README.md)): was ein gezeichnetes Bild kostet und was der Match-Service eines Simulationsframes kostet (der Schwanz des Häkchens und die Rahmen- und Weltkopie, die das nächste Häkchen zum Zeichnen hinterlässt, ohne das Häkchen selbst). Ihre Summe ist der Client-Frame: ein Bild eines Simulationsframes, unabhängig von Bild und Tickraten. Das Bild ist im Standardzoom 1024x768 groß: Das ausgeblendete Fenster öffnet sich in VERAs Startgröße (`VERA_LAUNCH_WINDOW_SIZE`) und ein Streichholz wird in der Größe seines Fensters gezeichnet.

Jede Figur wird dreimal genommen, jeder Lauf unter der Build-Sperre, die `tools.cargo_run` verwendet, sodass kein kooperierender Cargo-Build daneben läuft. Der Bericht gibt den Median und die Streuung der Läufe an, und der Benchmark schlägt fehl, wenn die Läufe einer Zahl um mehr als 5 % voneinander abweichen. Jeder Lauf des Kampfes muss unabhängig von der Thread-Anzahl mit demselben Status-Hash enden.

## Zahlen <a id="numbers"></a>

Gemessen an einem Apple M4 Mac mini (4 Leistungs- und 6 Effizienzkerne, 16 GB).

Die Basislinie ist die Engine vor der Arbeit, für die dieser Benchmark erstellt wurde (24.11.2026, `main` bei c8f724622 mit dem Benchmark selbst). Drei Durchläufe jeder Figur; Die Tabelle gibt ihren Median und in Klammern die Läufe an.

| Abbildung | Grundlinie | Ziel |
|---|---|---|
| Mittlerer Tick, jeder CPU-Thread | 85,5 ms (87,0, 85,3, 85,5) | 15 ms |
| 99. Perzentil-Tick, jeder CPU-Thread | 138,6 ms (138,6, 138,9, 137,0) | 69,3 ms |
| Mittlerer Tick, vier Threads | 88,3 ms (88,1, 88,3, 90,1) | 44,1 ms |
| Kundenrahmen | 15,8 ms (15,7, 15,8, 15,9) | 7,9 ms |

Der mittlere Tick betrug 84,2 ms und der größte 222 ms; Die 99. Perzentile der Vier-Thread-Läufe betrugen 142, 153 und 164 ms. Der Client-Frame betrug 5,3 ms für ein gezeichnetes Bild und 10,5 ms für den Match-Dienst eines Simulations-Frames. Der Prozess verbrauchte 2,2 Kerne mit jedem Thread im Pool und 1,6 mit vier: Der Tick war die Arbeit eines Threads. Jeder Lauf endete mit dem Status-Hash `2b60126ee960919b`.

`target/scale/runs.jsonl` behält jeden zeitgesteuerten Lauf bei, den eine Kasse durchführt.

Das Ziel: ein mittlerer Tick von höchstens 15 ms und der 99. Perzentil-Tick, der Vier-Thread-Tick und der Client-Frame jeweils höchstens die Hälfte ihrer Grundlinie.

## Abweichungen vom Sim-Maßstab <a id="sim-scale-deviations"></a>

Wenn sich die Engine von gamemd unterscheidet, um diese Zahlen zu erreichen, wird die Differenz neben ihrem Code als Abweichung im Sim-Maßstab (AGENTS.md) aufgezeichnet und hier aufgeführt.

- **Pfadsuche im Stau** ([path_batch.rs](../src/sim/movement/path_batch.rs)). Wenn acht oder mehr blockierte Einheiten in einem Frame um einen Weg um jeden sich bewegenden verbündeten Spieler herum bitten, stoppt die Suche bei 4.096 Erweiterungen, wo die ursprüngliche Einheit weitersucht, und ihre Einheit wartet erneut auf BlockagePathDelay-Frames, wie es eine neu blockierte Einheit tut, und sucht in der Zwischenzeit nach einem Weg durch den Verkehr. Auch die Suche nach blockierten Einheiten erhält in jedem Frame ein kleineres Budget: 16.384 Erweiterungen für die Wege herum und 32.768 für die Wege durch, statt jeweils 65.527. Im geschäftigsten Teil der Schlacht halbiert sich dadurch die Sucharbeit eines Frames, und eingeklemmte Einheiten finden etwas später ihren Weg.
- **Patrouillenscans verteilen sich über den Zeitraum** ([actions.rs](../src/sim/team_script_vm/actions.rs), `team_action_patrol_waypoint`). Der Anführer eines Patrouillenteams sucht alle `[AI] PatrolScan=` (14 Frames mit den Einzelhandelsregeln) nach einem Ziel, wie im Original, aber jedes Team auf seinem eigenen Frame dieses Zeitraums, dessen ID modulo der Zeitraum ist, wobei im Original jedes Team auf demselben Frame suchen muss. Ein Team schaltet also bis zu 13 Frames früher oder später eine Bedrohung ein, und, wie es in seinem ersten eigenen Zug ab diesem Frame (unten) aussieht, bis zu 16 später. Bei einem modifizierten `PatrolScan=` von weniger als vier Frames schaut ein Team in jedem eigenen Zug einmal alle vier Frames.
- **Patrol-Scans nebeneinander beantwortet** ([scan_batch.rs](../src/sim/world/techno_ai/scan_batch.rs)). Die Scans der in einem Frame fälligen Anführer werden zu Beginn des Teamschritts nebeneinander durchgeführt, gegen die Welt, wie sie damals war, und der Scan eines Anführers nimmt seine Antwort auf, während der Anführer und das Ziel der Antwort so stehen, wie der Scan sie gesehen hat. Was sich durch die Aktualisierung eines früheren Teams im selben Schritt ändert, beispielsweise eine Anweisung an seine Mitglieder, sieht der Scan eines Leiters einen Punkt später.
- **Nur Bild-Partikelsysteme** ([particles/spawn.rs](../src/sim/particles/spawn.rs), `Simulation::spawn_effect_particle_system`). In einem Match laufen die Funken eines elektrischen Blitzes und der Rauch eines beschädigten Objekts, dessen System und Partikeltypen nichts außer dem Bild (`RuleSet::particle_system_presentation_only`) ändern, außerhalb des Lockstep-Zustands, wie es die Nur-Bild-Effektanimationen tun: Jeder Frame läuft und zeichnet sie, aber sie nehmen keinen Logik- oder Anzeigeplatz, keine eindeutige ID oder Szenario-Zeichnung ein, kündigen kein Partikelende an, werden weder gehasht noch gespeichert und lassen den Schadensrauch-Slot des Objekts (`TechnoClass+0x310`) leer. Ein Rauch hört immer noch auf, wenn sein Besitzer stirbt, abstürzt, untergeht oder sich verhüllt, wie es bei einem geteilten Rauch der Fall ist. Die eindeutigen IDs und Draws späterer Objekte sowie der Status-Hash unterscheiden sich daher von denen von GameMDs. Ein Spieler sieht die gleichen Funken und den gleichen Rauch, außer nach einer Ladung: Ein Treffer erzeugt nur Rauch, da er das Objekt gelb oder rot macht. Ein beschädigtes Objekt hat also keinen Rauch, bis es durch einen Treffer rot oder nach einer Reparatur wieder gelb wird.
- **Teams aktualisieren sich in ihren eigenen Zügen** ([team_ai.rs](../src/sim/team_script_vm/team_ai.rs), `run_team_ai_pass`). Das Original aktualisiert jedes Team in jedem Frame. Hier aktualisiert ein Team einen von vier Frames, seinen eigenen Zug (der Frame plus seine ID ist ein Vielfaches von vier), und in den anderen Frames nur für das, was nicht warten kann, in dem Frame geschieht es wie im Original: ein Team, das sich bildet, rekrutiert oder neu gruppiert, ein Mitglied, das beitritt oder geht, eine abgeschlossene Skriptaktion oder `Coordinate_Attack` Neustart, das Ende einer Unterbrechung oder der Zeit einer Schutzaktion und ein sich bewegendes oder angreifendes Team, dessen Ziel verschwunden ist. Ein Team, das sich bewegt oder angreift (Aktionen 0, 1, 3, 4, 15, 16, 22, 46 bis 48, 53, 54, 58 und 59), bewacht (5), eine Mission erfüllt (11) oder nichts tut (2), wartet auf seinen Zug; Jede andere Aktion führt jeden Frame aus. Ein wartendes Team gibt seinen Mitgliedern also ihre nächsten Befehle, sieht sie ankommen und findet seine Mitte mit bis zu drei Frames Verspätung, und die Mitglieder, die eine `Carryall=` Bewegung eines Flugzeugs oder eine Patrouille eines Flugzeugs an die Wache sendet, indem sie das Ziel des Teams festlegen (was weder die Einzelhandelsregeln noch die Einzelhandels-KI tun), warten so lange, bis das Team sie weiterschickt. Sein Patrouillenscan und `Coordinate_Attack`s Überprüfung seines Anführers in jedem achten Frame werden in der ersten eigenen Runde von ihrem Frame aus ausgeführt, sodass jeder immer noch einmal pro Periode ausgeführt wird (oben jedoch ein Patrouillenscan mit weniger als vier Frames), und kein Timer, den ein Skript zählt, läuft länger. Im Kampf erhöht dies das Team von etwa 14 % des Simulationsthreads auf etwa 7 %.
