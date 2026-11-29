---
layout: default
title: "Optionale Phobos unbegrenzte Scharmützelfarben"
lang: de
---

# Optionale Phobos unbegrenzte Scharmützelfarben <a id="optional-phobos-unlimited-skirmish-colours"></a>

[English](../phobos-skirmish-unlimited-colors.md) · [简体中文](../zh-CN/phobos-skirmish-unlimited-colors.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos` und legen Sie `[General] SkirmishUnlimitedColors=yes` fest, damit ein Spawner jeden `[Colors]`-Eintrag als Spielerfarbe ansprechen kann. Das Feature ist Phobos `Phobos.INI.cpp`, Hook `InitRules_ThingsThatShouldntBeSerailized` bei `0x0052D21F` (6 Bytes), das den Schlüssel mit `CCINIClass::ReadBool` liest und dann `Game_GetLinkedColor` (`0x0069A310`) für den Rest des Prozesses patcht.

```ini
[General]
SkirmishUnlimitedColors=false  ; source default false
```

## Was der Haken ändert <a id="what-the-hook-changes"></a>

gamemd wandelt die Farbpriorität eines Spielers in einen Laufzeit-Farbschemaindex bei `0x0069A310` um. Vanilla beantwortet die `SessionClass`-Tabelle `[3, 11, 21, 29, 13, 25, 17, 15, 5]`, die die acht Multiplayer-Farben von YR plus die Standardfarben abdeckt. Die Schemaliste wird verdoppelt (zwei Schemata pro `[Colors]` Eintrag), sodass der ungerade Index der Prioritätstabelle geteilt durch zwei den `[Colors]` Eintrag erhält, den der Spieler erhält: Priorität 6 wählt Eintrag 8 aus.

Phobos schreibt sieben Bytes über den Funktionseintrag:

```text
mov eax, [esp+4]   ; the passed colour index
shl eax, 1
inc eax
```

Der Patch hat kein eigenes Return, daher wird die Ausführung im nativen Body bei `0x0069A317` fortgesetzt. Sein `jne` wird immer genommen (`2 * index + 1` ist ungerade, niemals Null), und das Ende bei `0x0069A328` liest immer noch die Prioritätstabelle für einen Wert unter 9. Ab Index 4 gibt die Funktion `2 * index + 1` zurück und der Eintrag `[Colors]` ist der Index, den der Spawner gesendet hat; mit Bestand rulesmd.ini, Index 6 ist der siebte Eintrag, `Orange=25,230,255` – die Beispiel-Phobos-Dokumente. Die Indizes 0–3 lesen stattdessen die Tabelleneinträge 1, 3, 5 und 7 (Schemata 11, 29, 25 und 15) und lösen sich in `[Colors]` Einträge 5, 14, 12 und 7 auf; VERA20K reproduziert beide Bereiche. Der Quellkommentar für diesen Patch lautet „Deaktivieren Sie Ares-Hook an dieser Adresse, damit unsere Logik ausgeführt werden kann“: Ares Hooks dieselben sieben Bytes für seine anpassbaren Dropdown-Farben, weshalb Phobos die beiden als sich gegenseitig ausschließend auflistet. VERA20K verfügt über keine Ares-Dropdown-Farbfunktion, daher ist hier nichts deaktiviert.

Jeder Verbraucher der Konvertierung folgt dem Modus, da der Haken global ist: der Start `HouseColorMap`, die Teilnehmerzeilen des Ladebildschirms und ihre Kartenmarkierungen, der Kartenübertragungstext, Farben der Auslösemeldung und Netzwerk-Chat-Zeilen. Eine YR-Lobby-Priorität, die kein `[Colors]`-Index ist, zeigt daher in diesem Modus eine andere Farbe, was die „unerwünschten Effekte“ darstellt, vor denen Phobos für den Aktien-Launcher warnt. Starten Sie das Spiel über einen Spawner-Client, der `[Colors]` Indizes sendet; Aus diesem Grund akzeptiert der spawn.ini Reader eines `phobos` Builds das gesamte Farbbyte.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/skirmish_colors.rs` — `SkirmishColorMode`, der gelesene Schlüssel und die Prioritätsumwandlung; Die Vanilla-Antwort bleibt in `rules/color_scheme.rs`.
- `rules/ruleset.rs` – der unveränderliche Modus und sein Konfigurations-Hash; `RuleSet::skirmish_colors()` beantwortet diesen Modus in einem Build ohne diese Funktion nie, daher tragen Anrufer kein `cfg`.
- `app/frontend/skirmish.rs` – der Start `HouseColorMap`.
- `app/frontend/cncnet_spawn.rs` – die spawn.ini Farbzulassungsbreite.
- `app/loading/progress_row.rs` / `pump.rs` / `pump/render.rs` – die Ladereihen, ihre Markierungsatlasschlüssel und der Kartenübertragungstext.
- `app/input/messages.rs` – Trigger- und Netzwerk-Chat-Farben.

## Reste <a id="residuals"></a>

- Die Scharmützel-Shell listet in diesem Modus die acht Dropdown-Farben von YR auf; Die Funktion ändert nur die Art und Weise, wie ein empfangener Index aufgelöst wird, wie Phobos dokumentiert. VERAs [extra lobby colours](skirmish-colors.md) werden bei eingeschaltetem Schlüssel nicht aufgelistet, da der Hook jedem Index seine eigene Bedeutung gibt.
- Beim Speichern werden die Prioritäten des Spielers aufgezeichnet, nicht der Modus. Durch das Laden eines Speicherstands, der mit der Funktion unter der anderen Einstellung erstellt wurde, werden die Prioritäten neu aufgelöst, was dem gleichen Verhalten entspricht wie das Bearbeiten des Schlüssels zwischen Sitzungen.
- `-2` ist der Zufalls-/Beobachtermarker der Lobby, kein Eintrag: Der Hook gibt dafür `-3` zurück, was keinen `[Colors]` Eintrag adressiert. VERA klemmt es auf Eintrag 0, wo der unberührte Launcher-Pfad den Beobachter im Standardschema belassen würde.
- Ein Index nach dem Ende von `[Colors]` greift auf die Standardschemarampe zurück, anstatt wie das native Array über die Liste hinauszulesen.
- Ein Standard-Build (nicht `phobos`) übernimmt die acht Prioritäten von YR und die zusätzlichen Lobbyfarben 9 bis 30 von VERA von spawn.ini ([skirmish colours](skirmish-colors.md)) und lehnt 8, die des Beobachters und alles über 30 ab.
- VERA liest den Schlüssel aus den geschichteten Regeln jedes Szenarios; Phobos liest es beim Start einmal aus RULESMD.INI (`0x0052D21F`), daher kann es nur in VERA durch eine Modus- oder Karten-INI geändert werden.
