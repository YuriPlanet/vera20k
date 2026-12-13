---
layout: default
title: "Optionale Phobos unbegrenzte Scharmützelfarben"
lang: de
---

# Optionale Phobos unbegrenzte Scharmützelfarben

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

In Phobos kann der Spawner mit `[General] SkirmishUnlimitedColors=yes` weitere Einträge aus `[Colors]` als Spielerfarben wählen. VERA20K unterstützt diese Einstellung noch nicht.

```ini
[General]
SkirmishUnlimitedColors=false  ; source default false
```

## Was der Haken ändert

gamemd wandelt eine Player-Farbpriorität in einen Laufzeit-Farbschemaindex bei `0x0069A310` um. Das Original beantwortet die `SessionClass` Tabelle `[3, 11, 21, 29, 13, 25, 17, 15, 5]`, die die acht Multiplayer-Farben von YR plus die Standardfarben abdeckt. Die Schemaliste wird verdoppelt (zwei Schemata pro `[Colors]`-Eintrag), sodass der ungerade Index der Prioritätstabelle geteilt durch zwei den `[Colors]`-Eintrag erhält, den der Spieler erhält: Priorität 6 wählt Eintrag 8 aus.

Phobos schreibt sieben Bytes über den Funktionseintrag:

```text
mov eax, [esp+4]   ; the passed colour index
shl eax, 1
inc eax
```

In Phobos führen die Prioritäten 0–3 über die Tabelleneinträge 1, 3, 5 und 7 zu den Farbschemata 11, 29, 25 und 15. Das entspricht den Einträgen 5, 14, 12 und 7 in `[Colors]`. Ab Index 4 gilt `2 * Index + 1`. Index 6 wählt in den Originalregeln die siebte Farbe `Orange=25,230,255`.

Phobos verwendet diese Zuordnung für Spielerfarben, Ladebildschirm, Kartenmarkierungen, Kartenübertragung, Triggernachrichten und Chat. Phobos erwartet Farbindizes vom Spawner. Lobby-Prioritäten können daher andere Farben ergeben. Diese Option ist mit den Dropdown-Farben von Ares inkompatibel.

VERA20K bietet eigene [Gefechtsfarben](skirmish-colors.md) für die Lobby. `SkirmishUnlimitedColors` in den Regeln oder auf der Karte hat keine Wirkung.

## Hinweise zum inaktiven Code

Der unten beschriebene Code ist im aktuellen Spiel inaktiv. Er lässt sich weder über eine Startoption noch über eine Karte aktivieren.

- `rules/skirmish_colors.rs` — `SkirmishColorMode`, der gelesene Schlüssel und die Prioritätsumwandlung; die Original-Antwort bleibt in `rules/color_scheme.rs`.
- `rules/ruleset.rs` – der unveränderliche Modus und sein Konfigurations-Hash; `RuleSet::skirmish_colors()` beantwortet diesen Modus in einem Build ohne diese Funktion nie, daher tragen Aufrufer kein `cfg`.
- `app/frontend/skirmish.rs` – der Start `HouseColorMap`.
- `app/frontend/cncnet_spawn.rs` – die spawn.ini Farbzulassungsbreite.
- `app/loading/progress_row.rs` / `pump.rs` / `pump/render.rs` – die Ladereihen, ihre Markierungsatlasschlüssel und der Kartenübertragungstext.
- `app/input/messages.rs` – Trigger- und Netzwerk-Chat-Farben.

## Reste

- Die Scharmützel-Shell listet in diesem Modus die acht Dropdown-Farben von YR auf; die Funktion ändert nur die Art und Weise, wie ein empfangener Index aufgelöst wird, wie Phobos dokumentiert. VERAs [extra lobby colours](skirmish-colors.md) werden bei eingeschaltetem Schlüssel nicht aufgelistet, da der Hook jedem Index seine eigene Bedeutung gibt.
- Beim Speichern werden die Prioritäten des Spielers aufgezeichnet, nicht der Modus. Durch das Laden eines Speicherstands, der mit der Funktion unter der anderen Einstellung erstellt wurde, werden die Prioritäten neu aufgelöst, was dem gleichen Verhalten entspricht wie das Bearbeiten des Schlüssels zwischen Sitzungen.
- `-2` ist der Zufalls-/Beobachtermarker der Lobby, kein Eintrag: Der Hook gibt dafür `-3` zurück, was keinen `[Colors]` Eintrag adressiert. VERA klemmt es auf Eintrag 0, wo der unberührte Launcher-Pfad den Beobachter im Standardschema belassen würde.
- Ein Index nach dem Ende von `[Colors]` greift auf die Standardschemarampe zurück, anstatt wie das native Array über die Liste hinauszulesen.
