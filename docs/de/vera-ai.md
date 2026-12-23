---
layout: default
title: "VERA-KI"
lang: de
---

# VERA-KI

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Im Gefecht, im LAN und online wählst du die KI für jeden Computer einzeln.

- **Leicht**, **Mittel** und **Brutal** verwenden Westwoods Original-KI in der jeweiligen Schwierigkeitsstufe. Sie nutzen die KI-Teams und Baupläne der Partie.
- **VERA-KI** wählt den adaptiven Kommandanten. Er passt Produktion und Angriffe an den Verlauf der Partie an.

## Wer sie spielt

Auch bei Mods und Karten mit eigenen Regeln gilt die Auswahl für jeden Platz. Die alte Einstellung `[General] VeraAI=` hat auf neue Partien keinen Einfluss. Kampagnen und auf der Karte vorgegebene Parteien behalten ihr eigenes Verhalten. Gespeicherte Partien und ältere Aufzeichnungen behalten ihre jeweilige KI.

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

Spielstände und Aufzeichnungen behalten die KI der ursprünglichen Partie. Beim Start mit einer gespeicherten Raumkonfiguration gelten die neuen Zuordnungen für Leicht, Mittel, Brutal und VERA-KI.

Online verwenden alle Teilnehmer denselben Build und die im Raum gewählte KI für jeden Platz.

## Direkte Partien

`sim-bench` spielt ein ganzes Scharmützel ohne Grafik und kann eine KI gegen die andere setzen:

```sh
python -m tools.cargo_run -- run --profile fast -p vera20k-core --bin sim-bench -- \
  --map Death.mmx --scenario skirmish --computers 2 --watchers 1 \
  --difficulty vera,hard --country Russia --seed 1 --ticks 60000
```

Mit `--difficulty vera,hard` spielt die VERA-KI gegen einen brutalen Gegner mit Original-KI. Für den Rückkampf vertauscht `--difficulty hard,vera` die Startplätze.

## Code

- `src/rules/vera_ai.rs`: `AiProfile`, die eingebauten Werte (`VeraAiRules`) und `AiRules`, das jedem KI-Verbraucher die Liste gibt, die sein Haus liest.
- `HouseState::play_ai_profile`: Der Scharmützelstart (`populate_launch_houses`) setzt die KI jedes Computers einmal, nach `SetDifficulty` (`0x4F6EC0`), und richtet seine erste Teamprüfung und `RepairDelay` neu an den Werten der VERA-KI aus.
- Die Verbraucher: Teamerstellung (`ai_team_creation.rs`), Basispläne (`base_plan_generation.rs`), zusätzliche Kriegsfabriken (`vera_extra_factory` in `ai_base_building.rs`), Superwaffenverteidigung (`superweapon/fire.rs`), Tarnungserkennung (`combat/greatest_threat.rs`) und automatisches Aufstellen der Infanterie (`techno_ai/mission_handlers.rs`).
- `SkirmishLaunchSession::computer_profile` bestimmt die KI für jeden Platz. Ältere Aufzeichnungen behalten ihre ursprüngliche Auswahl.
