---
layout: default
title: "NPatch-Funktionen und NPExt-Korrekturen"
lang: de
---

# NPatch-Funktionen und NPExt-Korrekturen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Seite beschreibt die NPatch-Funktionspfade und indexiert die NPExt-Fehlerbehebungs-Ketten. Hauptschalter, Speicher- und Netzwerkverhalten, Originalprojekt und Regeln zwischen Erweiterungen stehen in [NPatch-Kompatibilität](npatch.md).

## Funktionspfade

`[General] VehicleParachute=` wählt die Kabinenhaube für aus der Luft abgeworfene Nicht-Infanterie-Einheiten und fällt auf `Parachute=` zurück, wenn er nicht gesetzt ist. Die Infanterie behält `Parachute=`. Der Name verwendet die beibehaltene Animationsreferenz und die Eigentümer des Asset-Ladens, einschließlich der Beibehaltung leerer Ebenen und `none`-Löschung. Dies folgt NPSE 2.0 #359s ReadGeneral (`0xC31005..0xC31017`) und ObjectClass::Paradrop (`0x5F5ADD`, `0xC2B0E4`, `0xC2FA75`, `0xC2F939`) aus dem [autorenverlinkten Release-Laufwerk](https://zhytat.ysepan.com/). Fallschirmbomben und ihr `IsBomb=`-Zweig bleiben von der aktuellen Abstiegsimplementierung ausgeschlossen.

Pro Gebäude wiederholt `AIPlanningCount=` geeignete Basisplankandidaten vor der Startauswahl (`0x5056C1 → 0xC2C331`). Der Leser speichert ein Byte; der native Vorzeichenschleifenvergleich wiederholt die Zählungen 1–127, während die Null- und High-Bit-Zählungen einen Eintrag behalten. Der bestehende Planer und die RNG-Eigentümer verwalten den resultierenden Kandidatenvektor.

Pro Typ begrenzt `AIBuildLimit=` die KI-Produktion unter Verwendung der vorhandenen Eigentümer für verfolgte und produzierte Zählungen (`Factory_AI`, `0xC335A0..0xC33726`). Positive Grenzwerte schließen Limbo-Fabrikobjekte ein; nicht positive Grenzwerte vergleichen den Betrag mit beiden Zählern, und Null blockiert den Typ. Das Erreichen einer Obergrenze löscht die stehende Wahl, ohne den Basisplan voranzutreiben. Ein abgedecktes Gebäude kann den Bau daher ins Stocken bringen.

Die Marinefahrzeugauswahl von NPSE nutzt den vorhandenen Eigentümer der mobilen Auswahl. House Update fragt die Land- und Seekanäle der Reihe nach (`0xC33AB0`) und teilt die Harvester-Entscheidung und die Teamauswahl. Suggest_New_Object liest den Kanal des Produzenten (`0xC2F130`); Exit, Abbruch und Build-Limit-Ablehnung löschen die entsprechende Auswahl (`0xC33940`, `0xC33B50`, `0xC33570`). Diese Pfade laufen, wenn die Daten des Spiels NPatch einschalten (`rules::npatch_switch`).

Der alte `[General] EnableAIBuildLimitation=yes`-Schalter wendet den gleichen Vergleich auf `BuildLimit=` an (NPExt-ext173-Leser `0xC2D132`, Gate `0xC2CF67`). Der Standardwert ist „Nein". Dies ist Kompatibilität mit dem [älteren NPExt-Release](https://ppmforums.com/topic-29537/npatch-extended-finally-released/); NPSE #359 ersetzte den globalen Schalter durch `AIBuildLimit=`. Wenn ein VERA-Regelsatz beides ausdrücklich setzt, gelten beide Einschränkungen, bevor die Produktion beginnt. Das Löschen einer Auswahl überspringt weder einen unbefriedigten Bauplanknoten noch garantiert es, dass der mobile Auswähler einen Typ ohne Obergrenze wählt.

`[General] DisableParallelAIQueues=` ist standardmäßig „Nein"; sein Schlüssel schaltet NPatch ein. NPatch Extended (ext173) schreibt denselben globalen Schalter `DisableAIParallelProduction=` („ob wir verhindern sollten, dass KI-Fabriken Einheiten ‚klonen'"). Der `ReadGeneral`-Hook von ext173 erreicht den Leser bei `0xC2BDDA..0xC2BDE7`, der `Rules+0x640` schreibt, unmittelbar vor `EnableAIBuildLimitation` bei `Rules+0x641`; `0xC2D482` steuert dieselben fünf Zähler. VERA liest zuerst den NPSE-Namen und wechselt zum ext173-Namen, wenn dieser fehlt oder nicht analysierbar ist. Die Revision aus der Zeit um 2022, die [PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) diskutiert, legt den Namen pro Typ fest; hier wird nur `[General]` herangezogen, sodass ein Schlüssel in einem Typabschnitt ungelesen bleibt, anstatt diesen globalen Schalter anzusteuern. Der native NPSE-Leser behält das aktuelle Byte (`0xC30303..0xC3031A`); der Rules-Konstruktor setzt es auf Null (`0x66569B`). Mit „Ja" reserviert Factory_AI einen von fünf Hausproduktionszählern vor Kompatibilität, Zuteilung und Bau (`0xC2F07C`): Flugzeuge, Landfahrzeuge, Marinefahrzeuge, Infanterie und Gebäude. Nur Fahrzeuge werden durch `Naval=` geteilt. Der bestehende Eigentümer der Haus-KI-Produktion speichert und hasht diese Zähler.

Mobile Exits werden mit ihrem nativen Klassen-Zulassungspräfix freigegeben, bevor eine spätere Platzierung fehlschlagen kann; Gebäude werden nach erfolgreichem Unlimbo freigegeben (`0xC33940`, `0xC2F184`, `0xC2F1A3`). Abbruch gibt das Haus des gehaltenen Objekts vor der Rückerstattung frei (`0xC2EFB4`). Fehlgeschlagene Starts und PointerExpired behalten ihre Reservierung. Freigaben laufen unabhängig vom Schalter und klemmen vorzeichenbehaftete negative Zählungen auf Null, passend zu den ursprünglichen Hooks.

## Fehlerbehebungs-Ketten (NPExt-Änderungsprotokoll)

NPatch trägt außerdem die NPExt-Korrekturen (NPatch Extended) mit, die diese Implementierung übernommen hat: Jede Kette behebt einen Defekt des Originalspiels, mit NPatch-Daten sind sie also bewusste, dokumentierte Abweichungen vom nativen Verhalten, keine Paritätskorrekturen. Die Liste und ihre Politik stehen in [#3024](https://github.com/YuriPlanet/vera20k/issues/3024). Retail-Daten schalten keine davon ein. Zwei unabhängige Korrekturen laufen in jedem Build: Eine Kriegsfabrik, die erobert wird, während sie eine Einheit ausgibt, gibt sie weiterhin aus ([#3593](https://github.com/YuriPlanet/vera20k/issues/3593)), und ein `Crashable=`-Transporter wie der Night Hawk, der am Boden zerstört wird, lässt seine Passagiere aussteigen, statt sie zu töten ([#2958](https://github.com/YuriPlanet/vera20k/issues/2958)). Jede implementierte Korrektur hält ihren Issue, den übernommenen NPExt-Eintrag und die native Stelle des Defekts neben dem Rust fest, das sie ändert. Die Ketten sind nach Verhalten aufgeteilt:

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
