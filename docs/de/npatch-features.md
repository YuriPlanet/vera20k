---
layout: default
title: "NPatch-Funktionen und NPExt-Korrekturen"
lang: de
---

# NPatch-Funktionen und NPExt-Korrekturen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Seite beschreibt die NPatch-Funktionspfade, einschließlich zusätzlicher Seiten ohne Ares, und indexiert die NPExt-Fehlerbehebungs-Ketten. Hauptschalter, Speicher- und Netzwerkverhalten, Originalprojekt und Regeln zwischen Erweiterungen stehen in [NPatch-Kompatibilität](npatch.md).

## Funktionspfade

`[General] VehicleParachute=` wählt die Kabinenhaube für aus der Luft abgeworfene Nicht-Infanterie-Einheiten und fällt auf `Parachute=` zurück, wenn er nicht gesetzt ist. Die Infanterie behält `Parachute=`. Der Name verwendet die beibehaltene Animationsreferenz und die Eigentümer des Asset-Ladens, einschließlich der Beibehaltung leerer Ebenen und `none`-Löschung. Dies folgt NPSE 2.0 #359s ReadGeneral (`0xC31005..0xC31017`) und ObjectClass::Paradrop (`0x5F5ADD`, `0xC2B0E4`, `0xC2FA75`, `0xC2F939`) aus dem [autorenverlinkten Release-Laufwerk](https://zhytat.ysepan.com/). Fallschirmbomben und ihr `IsBomb=`-Zweig bleiben von der aktuellen Abstiegsimplementierung ausgeschlossen.

Pro Gebäude wiederholt `AIPlanningCount=` geeignete Basisplankandidaten vor der Startauswahl (`0x5056C1 → 0xC2C331`). Der Leser speichert ein Byte; der native Vorzeichenschleifenvergleich wiederholt die Zählungen 1–127, während die Null- und High-Bit-Zählungen einen Eintrag behalten. Der bestehende Planer und die RNG-Eigentümer verwalten den resultierenden Kandidatenvektor.

Pro Typ begrenzt `AIBuildLimit=` die KI-Produktion unter Verwendung der vorhandenen Eigentümer für verfolgte und produzierte Zählungen (`Factory_AI`, `0xC335A0..0xC33726`). Positive Grenzwerte schließen Limbo-Fabrikobjekte ein; nicht positive Grenzwerte vergleichen den Betrag mit beiden Zählern, und Null blockiert den Typ. Das Erreichen einer Obergrenze löscht die stehende Wahl, ohne den Basisplan voranzutreiben. Ein abgedecktes Gebäude kann den Bau daher ins Stocken bringen.

Die Marinefahrzeugauswahl von NPSE nutzt den vorhandenen Eigentümer der mobilen Auswahl. House Update fragt die Land- und Seekanäle der Reihe nach (`0xC33AB0`) und teilt die Harvester-Entscheidung und die Teamauswahl. Suggest_New_Object liest den Kanal des Produzenten (`0xC2F130`); Exit, Abbruch und Build-Limit-Ablehnung löschen die entsprechende Auswahl (`0xC33940`, `0xC33B50`, `0xC33570`). Diese Pfade laufen, wenn die Daten des Spiels NPatch einschalten (`rules::npatch_switch`).

Der alte `[General] EnableAIBuildLimitation=yes`-Schalter wendet den gleichen Vergleich auf `BuildLimit=` an (NPExt-ext173-Leser `0xC2D132`, Gate `0xC2CF67`). Der Standardwert ist „Nein". Dies ist Kompatibilität mit dem [älteren NPExt-Release](https://ppmforums.com/topic-29537/npatch-extended-finally-released/); NPSE #359 ersetzte den globalen Schalter durch `AIBuildLimit=`. Wenn ein VERA-Regelsatz beides ausdrücklich setzt, gelten beide Einschränkungen, bevor die Produktion beginnt. Das Löschen einer Auswahl überspringt weder einen unbefriedigten Bauplanknoten noch garantiert es, dass der mobile Auswähler einen Typ ohne Obergrenze wählt.

`[General] DisableParallelAIQueues=` ist standardmäßig „Nein"; sein Schlüssel schaltet NPatch ein. NPatch Extended (ext173) schreibt denselben globalen Schalter `DisableAIParallelProduction=` („ob wir verhindern sollten, dass KI-Fabriken Einheiten ‚klonen'"). Der `ReadGeneral`-Hook von ext173 erreicht den Leser bei `0xC2BDDA..0xC2BDE7`, der `Rules+0x640` schreibt, unmittelbar vor `EnableAIBuildLimitation` bei `Rules+0x641`; `0xC2D482` steuert dieselben fünf Zähler. VERA liest zuerst den NPSE-Namen und wechselt zum ext173-Namen, wenn dieser fehlt oder nicht analysierbar ist. Die Revision aus der Zeit um 2022, die [PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) diskutiert, legt den Namen pro Typ fest; hier wird nur `[General]` herangezogen, sodass ein Schlüssel in einem Typabschnitt ungelesen bleibt, anstatt diesen globalen Schalter anzusteuern. Der native NPSE-Leser behält das aktuelle Byte (`0xC30303..0xC3031A`); der Rules-Konstruktor setzt es auf Null (`0x66569B`). Mit „Ja" reserviert Factory_AI einen von fünf Hausproduktionszählern vor Kompatibilität, Zuteilung und Bau (`0xC2F07C`): Flugzeuge, Landfahrzeuge, Marinefahrzeuge, Infanterie und Gebäude. Nur Fahrzeuge werden durch `Naval=` geteilt. Der bestehende Eigentümer der Haus-KI-Produktion speichert und hasht diese Zähler.

Mobile Exits werden mit ihrem nativen Klassen-Zulassungspräfix freigegeben, bevor eine spätere Platzierung fehlschlagen kann; Gebäude werden nach erfolgreichem Unlimbo freigegeben (`0xC33940`, `0xC2F184`, `0xC2F1A3`). Abbruch gibt das Haus des gehaltenen Objekts vor der Rückerstattung frei (`0xC2EFB4`). Fehlgeschlagene Starts und PointerExpired behalten ihre Reservierung. Freigaben laufen unabhängig vom Schalter und klemmen vorzeichenbehaftete negative Zählungen auf Null, passend zu den ursprünglichen Hooks.

## Zusätzliche Seiten ohne Ares

`[Sides]` registriert bereits eine vierte und weitere Seiten; `Side=` eines Country wählt sie. Wenn NPatch läuft und Ares aus ist, liest VERA für jede Seite ab Index 3 denselben Ares-Abschnitt pro Seite. Der Abschnittsname ist der Schlüssel aus `[Sides]` (`[Fourth]`, `[Fifth]`, ...), und die Felder tragen die Ares-Namen:

```ini
[Sides]
...
Fourth=x
Fifth=y

[Fourth]
Crew=PLA
Engineer=PLAENG
Technician=PLATECH
DefaultDisguise=PLA
SurvivorDivisor=100
AI.BaseDefenses=FACAN,FASAM
AI.BaseDefenseCounts=25,22,6
ParaDrop.Types=PLA
ParaDrop.Num=8
EVA.Tag=...
Sidebar.MixFileIndex=4
CampaignScore.Background=...
CampaignScore.Name=...
CampaignScore.Transmission=...
CampaignScore.Score=...
MultiplayerScore.Background=...
MultiplayerScore.Name=...
MultiplayerScore.Sidebar=...
MultiplayerScore.Palette=...
ToolTipColor=...
MessageTextColor=...

[Fifth]
Crew=...
Sidebar.MixFileIndex=5
```

Das sind keine NPatch-Aliase: Ein Spiel mit Ares liest sie genauso, ein Spiel ohne beide Erweiterungen liest keine und behält die Stock-Pfade. `Sidebar.MixFileIndex=4` lädt `sidec04.mix`, `5` lädt `sidec05.mix` und so weiter; ohne den Schlüssel gilt der initialisierte Wert der Seite. Es gibt keine NPatch-Vorgaben für `Fourth*`, `FourthLoad`, `[Maximums] _StillUseYuriUI`, EVAMD `Fourth=`, S04/MP04 oder `sidec04`. Für eine andere Datei oder Farbe wird der Ares-Schlüssel direkt in den Abschnitt dieser Seite geschrieben.

`NPatch=yes`, die Starteinstellung **On** oder ein NPatch-eigener Schlüssel aktiviert den Leser für zusätzliche Seiten. Die Ares-SideExt-Schlüssel allein schalten NPatch nicht ein; eine Ares-Mod wird also nicht als NPatch missverstanden.

NPatch ergänzt nur die Optionen, die Ares nicht hat:

```ini
[General]
; seitindizierte Listen für die dritte und weitere Seiten (Seiten 0/1 behalten Stock-Tore)
SideGateOne=,,YAGATE,FGATE,XGATE
SideGateTwo=,,YAGATE,FGATE,XGATE
OverlayWalls=2,26,243,250,6
PlayableCountries=9
```

`OverlayWalls` ordnet jeder Seite das Mauer-Overlay an derselben Listenposition zu.
Zulässig sind Dezimalzahlen von 0 bis 65534, die Overlay-IDs, die ein laufendes Spiel registrieren kann; `65535` ist der Kein-Overlay-Sentinel und verwirft die Liste wie jeder ungültige Eintrag. Ist ein Eintrag leer oder ungültig,
bleibt die bisherige Zuordnung für alle Seiten erhalten. Für Seiten nach dem Ende
einer gültigen Liste gelten die Standardwerte für GAWALL, NAWALL, die Yuri-Mauer
und die vierte Mauer. Dieselbe Liste beantwortet auch normale Wandabfragen und Funkenkollisionen. `SideGateOne/Two` sind seitindizierte Torlisten: Eine leere Kommaposition behält den Index, `SideGateOne=,,YAGATE,FGATE,XGATE` legt also `YAGATE` auf Seite 2, `FGATE` auf Seite 3 und `XGATE` auf Seite 4. Ein Tor steht auf der Wand seines eigenen Hauses, wenn das Overlay dem `OverlayWalls`-Eintrag dieser Seite entspricht; eine beschädigte Wand des passenden Overlays darf wieder aufgebaut werden. `PlayableCountries` ist der höchste Country-Index, den eine Random-Ziehung erreichen darf; ohne ihn bleibt es beim Stock-Wert `9`. Er begrenzt die Stock-Ziehung und, während NPatch läuft, auch die gewichtete Ares-Ziehung. Diese Schlüssel sind NPatch-eigen, ihr Vorhandensein schaltet NPatch also ein; die Ares-Schlüssel der zusätzlichen Seiten oben tun das nicht.

Ohne Ares verwendet ein AIMD-`AITriggerTypes`-Seitentoken dieselbe Ares-Zuordnung: Token `N` lässt nur Seitenindex `N-1` zu, das vierte Token also Seite 3; Stock behandelt Token außerhalb 1-3 weiterhin als uneingeschränkt. Ein Spielstand behält den Seitenindex jedes Hauses, und das Laden eines Spielstands mit vierter oder späterer Seite in Regeln mit weniger zugewiesenen Seiten wird vor der Wiederherstellung der Häuser abgelehnt, statt über die neu aufgebaute Registry hinaus zu indizieren.

## Fehlerbehebungs-Ketten (NPExt-Änderungsprotokoll)

NPatch trägt außerdem die NPExt-Korrekturen (NPatch Extended) mit, die diese Implementierung übernommen hat: Jede Kette behebt einen Defekt des Originalspiels, mit NPatch-Daten sind sie also bewusste, dokumentierte Abweichungen vom nativen Verhalten, keine Paritätskorrekturen. Die Liste und ihre Politik stehen in [#3024](https://github.com/YuriPlanet/vera20k/issues/3024). Retail-Daten schalten keine davon ein. [Originale Gameplay-Fehler beheben](../en/original-bug-fixes.md) spielt viele davon ohne NPatch, darunter Eintrag 29: Ein `Crashable=`-Transporter wie der Night Hawk, der am Boden zerstört wird, lässt seine Passagiere aussteigen, statt sie zu töten ([#2958](https://github.com/YuriPlanet/vera20k/issues/2958)). Die Option spielt außerdem VERAs engere Form von [#2949](https://github.com/YuriPlanet/vera20k/issues/2949), die nur die Einzelschüsse eines Fahrzeugs mit zwei seitlichen Rohren abwechseln lässt, und eine VERA-Korrektur, die NPatch nicht enthält: Eine Kriegsfabrik, die erobert wird, während sie eine Einheit ausgibt, gibt sie weiterhin aus ([#3593](https://github.com/YuriPlanet/vera20k/issues/3593)). Bis es die Option gab, liefen diese drei in jedem Build. Jede implementierte Korrektur hält ihren Issue, den übernommenen NPExt-Eintrag und die native Stelle des Defekts neben dem Rust fest, das sie ändert. Die Ketten sind nach Verhalten aufgeteilt:

<a id="rules-and-repeated-ini-reads"></a>
<a id="superweapon-and-ai-strategy"></a>

- [NPatch-Korrekturen: Regeln und KI](npatch-fixes-rules-ai.md) — Regeln-Lesevorgänge, Superwaffen und KI-Strategie.

<a id="combat-target-order-fire-and-damage-eligibility"></a>
<a id="weapon-wave-and-projectile-source-path-and-range"></a>

- [NPatch-Korrekturen: Kampf und Waffen](npatch-fixes-combat.md) — Ziel, Befehl, Feuer und Schadenszulässigkeit; Waffen, Wellen und Projektile.

<a id="building-placement-construction-economy-and-sensors"></a>

- [NPatch-Korrekturen: Gebäude und Wirtschaft](npatch-fixes-buildings.md) — Platzierung, Bau, Wirtschaft und Sensoren.

<a id="movement-crash-ejection-garrison-and-lifecycle"></a>
<a id="capture-mind-control-lift-and-retaliation"></a>

- [NPatch-Korrekturen: Bewegung und Kontrolle](npatch-fixes-movement-control.md) — Bewegung, Absturz, Ausstieg und Garnison; Eroberung und Gedankenkontrolle.

<a id="ui-presentation-audio-and-scenario-lifetime"></a>

- [NPatch-Korrekturen: Oberfläche und Szenario](npatch-fixes-ui.md) — Oberfläche, Darstellung, Audio und Szenariolebensdauer.
