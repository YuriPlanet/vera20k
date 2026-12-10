---
layout: default
title: "VERA-KI"
lang: de
---

# VERA-KI

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Computerspieler in einem Scharmützel oder einer Netzwerkpartie spielen VERA-KI: die KI des Originalspiels mit VERAs eigenen Werten für einige der Regelschlüssel, die sie liest. Sie schickt Teams häufiger aus, baut mehr Basisverteidigungen, repariert früher und entdeckt einen feuernden Mirage-Panzer häufiger. Außerdem baut sie mehr Kriegsfabriken, wenn sie Geld übrig hat. In neuen Partien gelten für den brutalen VERA-Kommandanten dieselben Regeln für Startgeld, Verkaufserstattung, Kampfwerte und Produktion wie für einen Spieler desselben Landes, plus 1 virtueller Erzläuterer (`VirtualPurifiers=1`, +25 % auf Erz und Edelsteine bei `PurifierBonus=.25`, statt 4 bei der Original-KI).

VERA-KI ist eine VERA-Verbesserung und der Standard. Die KI des Originalspiels ist nur einen Schalter entfernt.

## Wer sie spielt

- Jeder Computerplatz eines Scharmützels oder Netzwerkspiels, auf jedem Schwierigkeitsgrad.
- Nicht menschliche Spieler, Kampagnenmissionen oder die eigenen Häuser einer Karte: Sie spielen die KI des Originalspiels.
- Nicht die Computer in einem Spiel, dessen Mod eigene Regeln mitbringt (`rulesmd.ini`). Diese Regeln setzen die eigenen KI-Schlüssel des Mods, daher spielen seine Computer die KI des Originalspiels, sofern sie nicht `[General] VeraAI=yes` setzen. Ein Mod ohne Regeln, etwa ein Kartenpaket oder neue Grafik, spielt die Regeln des Originalspiels und VERA-KI.

## Ausschalten

- **Optionen, Spieloptionen, Original-KI** (`[VERA] OriginalAI=yes` in VERA.INI): Die Computer des nächsten Offline-Spiels, darunter das Ein-Mensch-Spiel eines Launchers, spielen die KI des Originalspiels. Online-Räume und die Netzwerkpartien eines Launchers ignorieren das Kästchen, daher trifft jeder Spieler dort auf VERA-KI und ein Raum hat nichts Neues zu vereinbaren. Der Regel-Digest der Launcher-Probe lässt das Kästchen aus, wie er die Gebäudeproduktionswarteschlange auslässt. Ein Ein-Mensch-Start, der ihn prüft (`ExpectedRulesDigest`), wird daher abgelehnt, solange eines von beiden an ist, mit Angabe des Grundes.
- **`[General] VeraAI=no`** in der `rulesmd.ini` eines Mods oder einer Karte schaltet VERA-KI für jeden Computer dieses Spiels aus, auch online. Das Kästchen Original-KI schreibt diesen Schlüssel in die Regeln, von denen jedes Offline-Szenario startet.

```ini
[General]
VeraAI=no   ; Standard: ja
```

## Was sie ändert

Jeder Schlüssel unten ist ein Regelschlüssel, den die Original-KI bereits liest. Ein Computer, der VERA-KI spielt, liest an seiner Stelle VERAs Wert; alles andere ist die KI des Originalspiels und die Regeln der Partie. Die Werte sind ins Spiel eingebaut (`src/rules/vera_ai.ini`); ein Mod oder eine Karte ändert sie nicht. Listen laufen wie die Listen der Regeln vom härtesten Fall zuerst: Brutal, Mittel, Leicht. Retail schreibt `TeamDelays=` mit Easy zuerst, die Schwierigkeitstabelle liest sie mit Brutal zuerst. `RepairDelay=` stammt aus den Schwierigkeitsabschnitten; `SetDifficulty` (`0x4F6EC0`) gibt Brutal die `[Easy]`-Zeile und Easy die `[Difficult]`-Zeile. Die Retail-Spalte listet, was jeder Schwierigkeitsgrad spielt, Brutal zuerst.

| Schlüssel | VERA-KI | Retail | Was er entscheidet |
| --- | --- | --- | --- |
| `TeamDelays=` | 900,1500,3000 | 2000,2500,3500 | Frames zwischen den Prüfungen zur Teamerstellung, also wie oft Teams ausrücken. Die erste Prüfung addiert weiterhin die Phase des Hauses, 175 Frames pro Haus. |
| `TotalAITeamCap=` | 45,35,30 | 30,30,30 | Die meisten Teams, die das Haus gleichzeitig führt. |
| `AlliedBaseDefenseCounts=` | 30,22,6 | 25,20,6 | Basisverteidigungs-Knoten, die ein alliierter Basisplan einfügt. |
| `SovietBaseDefenseCounts=` | 30,24,6 | 25,22,6 | Dasselbe für die Sowjets. |
| `ThirdBaseDefenseCounts=` | 30,24,6 | 25,22,6 | Dasselbe für Yuri. |
| `RepairDelay=` | .01,.015,.05 | .02,.02,.05 | Minuten, die ein beschädigtes Gebäude wartet, bevor das Haus erneut über seine Reparatur entscheidet. Retail hat einen Wert je Schwierigkeitsabschnitt. |
| `AISuperDefenseProbability=` | 100,80,25 | 90,50,10 | Prozentchance, einen Kraftschild zu errichten, wenn eine Superwaffe auf seine Basis zielt. |
| `DisabledDisguiseDetectionPercent=` | 40,15,5 | 15,5,2 | Prozentchance, dass eine seiner Einheiten einen Mirage-Panzer durchschaut, der gerade gefeuert hat. |
| `AIAutoDeployFrameDelay=` | 5,15,60 | 15,25,100 | Frames, die seine bewachende Infanterie wartet, bevor sie sich aufstellt. |

VERA-KI liest außerdem `MinimumAIDefensiveTeams=` und `MaximumAIDefensiveTeams=` aus ihrer Datei, die sie auf den Werten der Partie belässt: Die Retail-Werte 1 und 2 schnitten im direkten Vergleich besser ab als weniger oder mehr Teams zu Hause. Die Basisverteidigungszahlen ersetzen auch `AI.BaseDefenseCounts=` einer Seite in Ares. Das `TeamDelayPercent=` einer Kommandantenpersönlichkeit ([Kommandantenpersönlichkeiten](ini-commander-personalities.md)) skaliert die `TeamDelays=` der VERA-KI, und `AIMassTeamPhase=` ([Massenteamphase](../en/ai-mass-team-phase.md)) umschließt ihre Phase wie die des Originals.

### Mehr Kriegsfabriken

Die KI des Originalspiels baut eine Kriegsfabrik. Ein VERA-KI-Computer baut mehr, wenn er Geld hat, das er nicht ausgeben kann: Solange er `ExtraFactoryCredits=` hält und jede geplante Kriegsfabrik steht, plant er eine weitere als sein nächstes Gebäude, bis zu `WarFactoryCounts=` (die erste eingeschlossen). Der brutale VERA-Kommandant baut wie ein Spieler ein Fahrzeug zur Zeit. Zusätzliche Fabriken verkürzen die Bauzeit durch `MultipleFactory=`. Bei den Originalwerten braucht ein Panzer mit zwei Fabriken 80 % und mit drei Fabriken 64 % der normalen Bauzeit. Die Zahl folgt der Partie: Ein Computer auf einer reichen Karte oder mit mehr Startgeld baut mehr, einer mit zu wenig Geld keine. Eine zerstörte wird wie jedes geplante Gebäude erneut gebaut. Nur brutale Computer bauen zusätzliche Kriegsfabriken; mittlere und leichte behalten die eine des Originals.

| Schlüssel | VERA-KI | Was er entscheidet |
| --- | --- | --- |
| `ExtraFactoryCredits=` | 5000,5000,5000 | Guthaben, das es hält, bevor es eine weitere Kriegsfabrik plant. |
| `WarFactoryCounts=` | 3,1,1 | Die meisten Kriegsfabriken, die es plant, die erste eingeschlossen. |

Diese beiden Schlüssel sind VERA-KIs eigene; die KI des Originalspiels liest keinen davon. Ein Computer plant keine Kriegsfabrik, die er nicht bauen darf: keine über das Baulimit hinaus, das für Spieler gilt (`BuildLimit=`), und keine ohne ihre Voraussetzungen, da ein geplantes Gebäude, das er nicht bauen darf, seine Basis anhält. Findet eines keinen Platz, wartet es am Ende seines Plans, sodass der Rest seiner Basis weiter entsteht, und er plant kein anderes, solange jenes wartet.

Die frühere Team-KI konnte Fahrzeuge parallel bauen. Mit ihr wurden die Werte in headless VERA-KI gegen Partien der Original-KI (unten) auf Brutal abgestimmt, beide Seiten auf demselben Land. Auf neun Zwei-Spieler-Karten, jede von beiden Plätzen als Sowjets, Alliierte und Yuri gespielt, gewann VERA-KI 16 von 54 Partien und die Original-KI 8, bevor sie zusätzliche Kriegsfabriken baute, und 22 zu 4 mit ihnen. Von den 28, die 60.000 Frames dann nicht entschieden, die Hälfte davon als Alliierte, lag VERA-KI in 24 vorn. Auf sechs weiteren Karten (GoldSt, Kaliforn, PowdrKeg, Transylv, Tsunami und IsleLand) brachten die zusätzlichen Kriegsfabriken sie von 5 Siegen gegen 3 auf 12 gegen 3. Drei Kriegsfabriken waren höchstens besser als vier.

## Spielstände, Wiedergaben und Onlinespiel

Ein Spielstand bewahrt die KI, die jeder Computer spielt. Spielstände und Replays des ersten adaptiven Kommandanten behalten ihre damaligen Wirtschafts-, Kampf- und Produktionsregeln. Ein Spielstand von vor VERA-KI lädt seine Computer als Original-KI, die KI, die sie spielten. Eine Wiedergabe bewahrt die Regeln des Spielers, darunter das Kästchen Original-KI, daher spielt sie die aufgezeichnete KI ab. Ein Scharmützel- oder Online-Replay von vor VERA-KI, das Computer enthält, wird beim Start abgelehnt, da seine Computer Original-KI spielten.

VERA-KI ändert keine Nachricht zwischen Spiel, Lobby und Relay. Jeder Spieler in einem Online-Raum führt denselben Build aus (ein anderer Build wird beim Beitritt abgelehnt), daher spielen alle dieselben Computer. Das `VeraAI=` eines Mods oder einer Karte ist Teil seiner Regeln, die die Regelprüfung vergleicht.

## Direkte Partien

`sim-bench` spielt ein ganzes Scharmützel ohne Grafik und kann eine KI gegen die andere setzen:

```sh
python -m tools.cargo_run -- run --profile fast -p vera20k-core --bin sim-bench -- \
  --map Death.mmx --scenario skirmish --computers 2 --watchers 1 \
  --difficulty hard --country Russia --original-ai 2 --seed 1 --ticks 60000
```

`--original-ai 2` setzt `Computer2` als Original-KI und den anderen Computer als VERA-KI. `--watchers 1` beendet die Partie, wenn eine Seite besiegt ist, mit einer Zeile `match decided`, die die KI des Siegers nennt. Jeder Lauf endet mit einer Zeile `computer` pro Computer: was ihm bleibt, was er ausgegeben und gebaut hat und was er verloren hat. Spiele jede Karte und jeden Seed zweimal mit getauschten Plätzen (`--original-ai 1`), da eine Startposition eine Partie allein entscheiden kann.

## Code

- `src/rules/vera_ai.rs`: `AiProfile`, die eingebauten Werte (`VeraAiRules`) und `AiRules`, das jedem KI-Verbraucher die Liste gibt, die sein Haus liest.
- `HouseState::play_ai_profile`: Der Scharmützelstart (`populate_launch_houses`) setzt die KI jedes Computers einmal, nach `SetDifficulty` (`0x4F6EC0`), und richtet seine erste Teamprüfung und `RepairDelay` neu an den Werten der VERA-KI aus.
- Die Verbraucher: Teamerstellung (`ai_team_creation.rs`), Basispläne (`base_plan_generation.rs`), zusätzliche Kriegsfabriken (`vera_extra_factory` in `ai_base_building.rs`), Superwaffenverteidigung (`superweapon/fire.rs`), Tarnungserkennung (`combat/greatest_threat.rs`) und automatisches Aufstellen der Infanterie (`techno_ai/mission_handlers.rs`).
- `PersonalRules::original_ai` und `vera_ai::mod_scenario_root`: das Kästchen Original-KI und der Standard für die eigenen Regeln eines Mods (`AssetManager::mod_supplies`), beide in die Regelwurzel des Szenarios zusammengesetzt.
