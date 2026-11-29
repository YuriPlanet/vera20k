---
layout: default
title: "Smart-Befehl Strg+D"
lang: de
---

# Smart-Befehl Strg+D <a id="ctrld-smart-command"></a>

[English](../smart-command.md) · [简体中文](../zh-CN/smart-command.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Strg+D ist ein praktischer Einzelspieler-Hotkey, der zu einer von neun Aktionen aus der *gesamten* aktuellen Auswahl führt. Es handelt sich um eine Erstanbieterfunktion in jedem Build (kein `--features` erforderlich) und wird als `AutoLoad` in der Kategorie `vera20k` der Tastaturseite registriert, sodass es wie ein im Einzelhandel erhältlicher Hotkey zurückgesetzt oder gelöscht werden kann (`AutoLoad=0` hält es gelöscht). Strg+D wird als Neuladestandard installiert, wenn keiner der Namen über eine gespeicherte Bindung verfügt.

Der Schlüssel gibt immer nur gewöhnliche `Command`s aus – dieselben, die ein Mausklick erzeugen würde –, sodass bei einer Wiedergabe, einem Speichervorgang oder einem anderen Client identische Befehle angezeigt werden. Der Simulationszustand wird niemals direkt verändert. Bei der Zulassung (Kapazität, Allianz, Bunkerplätze, Eiserner Vorhang, …) handelt es sich um eine eigene schreibgeschützte Abfrage der Engine, sodass ein Auftrag nur dann gesendet wird, wenn der native Klick auch akzeptiert würde.

**Nur Einzelspieler.** In der Kampagne und im Gefecht (`session_mode().is_single_player()`) funktioniert der Schlüssel; Im LAN/WOL macht es nichts. Die Zielsuche und die „分散“-Zuweisung sind praktische Heuristiken, deren Ausgewogenheit für das Spielen im Netzwerk nicht berücksichtigt wurde.

## Designhaltung und zukünftiger Spielraum / 设计立场与未来扩展 <a id="design-stance-and-future-scope-设计立场与未来扩展"></a>

Unsere Position zu dieser Taste ist bewusst und es lohnt sich, darauf hinzuweisen, da ein Ein-Tasten-Befehl „Tu das Offensichtliche“ andernfalls wie ein unfairer Vorteil aussehen kann:

- **Im Einzelspielermodus ist es eine reine Annehmlichkeit.** In Kampagnen und Scharmützeln befehligt ein Spieler große Gruppen; Durch das Zusammenfassen von neun sich wiederholenden Mikroaktionen in einer Taste entfällt die Plackerei, nicht das Geschick. Es gibt nur die gewöhnlichen Befehle aus, die ein Mausklick ausführen würde, gewährt also keine Fähigkeit, die das Spiel nicht bereits zulässt.
- **Im Mehrspielermodus sollte es sich um einen Opt-In-Schalter und nicht um eine stille Regel handeln.** Die Tür wird absichtlich offen gelassen: Wenn sie aktiviert ist, können verbündete Spieler im PVE zusammenarbeiten (gemeinsames Laden, Garnisonieren, Reaktorspeisung, gegenseitiges Laden der Spulen); deaktiviert, bleibt es aus PVP heraus, wo ein Batch-Mikrobefehl das Gleichgewicht beeinträchtigen könnte. Der aktuelle Build ist nur für Einzelspieler verfügbar. Der Multiplayer-Wechsel ist eine zukünftige, explizite Spieler/Server-Wahl – niemals etwas, das hinter dem Rücken eines Spielers aktiviert wird.
- **Bei den neun Modi handelt es sich um einen Startsatz, nicht um eine Obergrenze.** Da es sich bei jedem Modus nur um eine Auswahl gewöhnlicher `Command`s handelt, kann derselbe Einsatz erweitert werden, um die Fähigkeiten von Ares und Phobos (ihre eigene Garnison, Angriff, Lieferung und Infiltrationsverhalten) abzudecken, ohne die Architektur zu ändern. Neue Modi werden als separate, sich gegenseitig ausschließende Rollen in `role_of` / `plan_mode` hinzugefügt.

我们的立场是明确的,值得写下来——因为一个"一键做显然之事"的命令,若不加说明,很容易被看成不公平的优势:

- **单人游戏里它是纯粹的便利性.** 战役与遭遇战正是玩家指挥大群单位的场合,把九种重复微操作收进一个键,省掉的是繁琐,而不是技巧.它发出的都是鼠标点击本就会产生的普通指令,没有赋予游戏本身不允许的任何能力.
- **多人游戏里它应当是可选开关,而不是悄悄生效的规则.** 我们有意留了这个扩展点:开启时,队友可以合作打 PVE (互相装车、进驻、喂反应炉、给磁暴线圈).充能）；关闭时,它就不出现在 PVP 里,避免批量微操作影响平衡.当前构建仅在单人模式启用；多人开关是未来一个明确的玩家/服务器选项——绝不会在玩家不知情的情况下默认开启.
- **九种模式是起点，不是上限.** 因为每种模式都只是挑选普通 `Command`，同一套分发机制可以继续扩展以支持 Ares und Phobos投送、渗透行为）,而无需改动架构。新模式以 `role_of` / `plan_mode` 中独立且 互斥的 Role 加入即可。

## Moduserkennung (gegenseitig ausschließend) <a id="mode-detection-mutually-exclusive"></a>

Der Modus wird aus den Gemeinsamkeiten aller ausgewählten Einheiten ausgewählt. Jede Einheit erhält eine Rolle aufgrund der spezifischsten Fähigkeit, und die Aktion wird nur ausgelöst, wenn *alle* Rollen übereinstimmen – eine gemischte Gruppe tut nichts (außer Transportbeladung). Der Befehl ist wichtig, da die Engine infiltrate = infiltrate | c4 | engineer | agent projiziert:

| Priorität | Ausgewählte Einheiten haben alle | Aktion | Ausgegebener Befehl |
|---|---|---|---|
| 1 | ein Träger **und** eine befahrbare Einheit (gemischt) | ausgewogene Transportladung | `MegaMission` + `Enter` |
| 2 | `Engineer=yes` | Reparatur / Eroberung von Gebäuden in der Nähe | `CaptureBuilding` |
| 3 | `C4=yes` | Sabotage von feindlichen Gebäuden in der Nähe | `PlantC4` |
| 4 | `Agent=yes` | in der Nähe befindliche feindliche Gebäude infiltrieren | `CaptureBuilding` |
| 5 | `Ivan=yes` | Bomben an nahe gelegenen Objekten anbringen | `Attack` |
| 6 | Sprengkopf der Sekundärwaffe `ElectricAssault=yes` | in der Nähe befindliche befreundete Spulen aufladen | `Attack` |
| 7 | `Infiltrate=yes` (und keines der oben genannten) | in der Nähe befindliche feindliche Gebäude infiltrieren | `CaptureBuilding` |
| 8 | `Occupier=yes`, kein Reaktor in Reichweite | Garnison in der Nähe von Strukturen | `CaptureBuilding` |
| 9 | Panzer (`Bunkerable=yes`) | Betreten Sie den nächstgelegenen Tankbunker | `MegaMission` + `Enter` |
| 10 | andere Infanterie | in der Nähe befindlichen Bioreaktor füttern | `MegaMission` + `Enter` |

Kleinschützen sind sowohl `Occupier=yes` als auch einfache Infanterie. Wenn sich ein Bioreaktor mit einem **freien `Passengers=`-Slot** innerhalb seiner (engen) 4-Zellen-Reichweite befindet, werden die Modi 8/10 zu „Reaktor“ statt zu „Garnison“ aufgelöst – ein direkter Reaktor gewinnt über ein Garnisonsgebäude weiter draußen, sodass er nicht mehr übersprungen wird. Ein voller Reaktor ist überhaupt kein Ziel: Er schaltet weder den Modus um, noch empfängt er Befehle, sodass die Soldaten ihre Garnisonsordnung einhalten, anstatt endlos in der Warteschlange zu stehen, um einen vollen Laderaum zu versorgen. Der Befehle pro Reaktor sind auf die verbleibende freie Kapazität begrenzt.

## Ziele und Reichweiten <a id="targets-and-ranges"></a>

| Aktion | Ziele | Bereich (Zellen) | Notizen |
|---|---|---|---|
| Transportladung | ausgewählte Träger | 30 | Original-AutoLoad-Guthaben |
| Ingenieur / Spion / Infiltrieren / Garnison / Reaktor | passende Gebäude | 10 (Reaktor 4) | Jeder ausgewählte Akteur erhält auf einmal einen Auftrag, der gleichmäßig über die Gebäude verteilt wird. Reaktoren sind auf ihre verbleibenden `Passengers=` Plätze begrenzt und volle Reaktoren erhalten keinen Befehle |
| C4 | feindliche `C4=yes` Gebäude | 10 | ein Akteur pro Ziel, damit sich Bomben nicht stapeln |
| Gebühr | freundliche `Overpowerable=yes` Spulen | 10 | bis zu drei Ladegeräte pro Spule |
| Tankbunker | leere `Bunker=yes` Strukturen | 5 | absichtlich eng, damit kein Panzer die Karte überquert; ein Tank pro Bunker |
| Ivan-Bombe | bombardierbarer lebender Feind Techno, keine Bombe bereits angebracht | 10 | eine Bombe pro Ziel; bombardiert niemals den Pflanzer oder einen Verbündeten |

Bereiche sind in Kartenzellen angegeben (1 Zelle = 256 Leptonen). Ziele müssen innerhalb des Radius von mindestens einem ausgewählten Akteur liegen.

## Rückmeldung <a id="feedback"></a>

Strg+D postet eine einheitliche EVA-Zeile, die durch die Option „Detaillierter EVA-Text“ gesteuert wird: `VERA:EvaAutoLoaded = Quick actioned {count} units` (zh-CN: `快捷操作了 {count} 个单位`). Bei der Zählung handelt es sich um die Anzahl der tatsächlich geplanten Befehle, niemals um eine Schätzung.

## Durchführung <a id="implementation"></a>

- `src/app/input/smart_command.rs` – Moduserkennung, Zielaufzählung, gleichmäßig verteilte Zuweisung und Befehlsgenerierung.
- `src/app/input/autoload.rs` – der von Modus 1 wiederverwendete Transport-Ladeplaner.
- `src/app/input/dispatch.rs` – leitet `HotkeyCommand::AutoLoad` an den Smart-Befehl weiter.
- Siehe [VeraX](verax.md) für den Erweiterungs-Namespace, aus dem dieser Hotkey verschoben wurde.
