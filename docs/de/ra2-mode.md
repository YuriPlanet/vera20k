---
layout: default
title: "RA2-Modus"
lang: de
---

# RA2-Modus <a id="ra2-mode"></a>

[English](../ra2-mode.md) · [简体中文](../zh-CN/ra2-mode.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein VERA-Feature, experimentell: VERA spielt Original Red Alert 2 anstelle von Yuri's Revenge aus den Red Alert 2-Dateien, die in einer Yuri's Revenge-Installation enthalten sind.

Aktivieren Sie **RA2-Modus** auf der Gameplay-Seite der Optionen. Sie ist standardmäßig deaktiviert, wird mit Ihren anderen Optionen (`[VERA] RA2Mode=` in VERA.INI) gespeichert und wird wie die Ares-Einstellung beim nächsten Start von VERA wirksam. Wenn Sie VERA mit `-ra2` starten, wird für diesen Start der RA2-Modus abgespielt, egal, was in der Box steht.

## Was ändert sich <a id="what-changes"></a>

- **Dateien.** Das Spiel liest zuerst die Archive von Alarmstufe Rot 2 (`ra2.mix` und die anderen ohne `md`) und verwendet die Archive von Yuri's Revenge nur für das, was ihnen fehlt. Seine Regeln sind `rules.ini`, `art.ini`, `ai.ini` und die Theater-INIs ohne `md`, was auch immer `config.toml`s `[ini]` sagt. Sein Text ist `ra2.csf`, mit `ra2md.csf` für fehlende Beschriftungen und seinen Untertiteln `subtitle.txt`.
- **Menüs.** Das Kampagnenmenü zeigt die drei Embleme von Alarmstufe Rot 2: Alliiert, Boot Camp und Sowjet. Die Ladebildschirme, der Exit-Dialog und die Paletten sind Alarmstufe Rot 2 und das Feld „YR Original Style“ hat keine Auswirkung.
- **Spielen.** Während sich Red Alert 2 anders spielt als Yuri's Revenge, folgt das Spiel dem Red Alert 2: Garnisonsgebäude feuern ihre eigene Waffe ab, mit dem eigenen Blitz der Waffe und einer Feuerrate, die mit den Bewohnern wächst; Gedankenkontrolle hält eine Einheit; die Waffenkammer bildet Infanterie zur Elite aus; das Krankenhaus heilt ohne Grenzen; die Klonbottiche recyceln Infanterie, wie es ein Schleifer tut; Computerspieler erhalten die in Alarmstufe Rot 2 integrierten Schwierigkeitswerte; und die Gesundheitsbalken, der Rang und die Munitionspunkte verwenden die Rahmen von Alarmstufe Rot 2.

## Online <a id="online"></a>

Der RA2-Modus ist Teil Ihrer Spielregeln, die die Spieler vor einem Spiel vergleichen. Ein Spieler im RA2-Modus kann nicht mit Spielern in Yuri's Revenge spielen. Wenn ein Raum oder ein Start ablehnt, nennt das Spiel dieses Spielers den RA2-Modus, die Spiele der anderen Spieler führen ihn als einen der Gründe auf, warum ein anderes Spiel abweichen kann, und ein Online-Raum sagt, dass der Spieler „RA2-Modus oder die in config.toml“ genannten INI-Dateien hat. Quick Match spielt Yuri's Revenge und fordert Sie auf, den RA2-Modus auszuschalten. Spieler, die es alle drauf haben, spielen zusammen ([Networking](Networking.md)). Die Browserversion verfügt über keinen RA2-Modus.

## Bekannte Lücken <a id="known-gaps"></a>

Der RA2-Modus ist neu und wurde nicht vollständig mit dem Original verglichen. Einige Menüs und Overlays zeigen möglicherweise immer noch Yuri's Revenge-Grafiken und ein Kampagnenauslöser in der zweiten alliierten Mission wird überprüft: Die Einnahme der Kapelle kann als Zerstörung gewertet werden. Bitte melden Sie, was sich von Alarmstufe Rot 2 unterscheidet.
