---
layout: default
title: "Optionale NPatch-Kompatibilität"
lang: de
---

# Optionale NPatch-Kompatibilität <a id="optional-npatch-compatibility"></a>

[English](../npatch.md) · [简体中文](../zh-CN/npatch.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


NPatch ist ein seit langem bestehender binärer Patch für Yuri's Revenge, der älter ist als die DLL-basierten Ares- und Phobos-Erweiterungen. VERA20K implementiert das unterstützte Verhalten in Rust. Aktivieren Sie es explizit:

```sh
cargo run --release --bin vera20k --features npatch
```

Die Funktion wird zu `rules::NPATCH_ENABLED` kompiliert. Ein Build ohne es ignoriert die Erweiterungsschlüssel und behält das Standardverhalten bei, wie ein Build ohne `phobos`.

`[General] VehicleParachute=` wählt die Kabinenhaube für aus der Luft abgeworfene Nicht-Infanterie-Einheiten und fällt auf `Parachute=` zurück, wenn sie nicht aktiviert ist. Die Infanterie behält `Parachute=`. Der Name verwendet die beibehaltene Animationsreferenz und Asset-Loading-Besitzer, einschließlich der Beibehaltung leerer Ebenen und `none` Clearing. Dies folgt auf NPSE 2.0 #359s ReadGeneral (`0xC31005..0xC31017`) und ObjectClass::Paradrop (`0x5F5ADD`, `0xC2B0E4`, `0xC2FA75`, `0xC2F939`) aus [author-linked release drive](https://zhytat.ysepan.com/). Fallschirmbomben und ihr `IsBomb=` Zweig bleiben von der aktuellen Abstiegsimplementierung ausgeschlossen.

Pro Gebäude wiederholt `AIPlanningCount=` geeignete Basisplankandidaten vor der Startauswahl (`0x5056C1 → 0xC2C331`). Der Reader speichert ein Byte; Der native Vorzeichenschleifenvergleich wiederholt die Zählungen 1–127, während die Null- und High-Bit-Zählungen einen Eintrag behalten. Der bestehende Planer und die RNG-Eigentümer verwalten den resultierenden Kandidatenvektor.

Pro Typ begrenzt `AIBuildLimit=` die KI-Produktion unter Verwendung der vorhandenen verfolgten und produzierten Eigentümer (`Factory_AI`, `0xC335A0..0xC33726`). Zu den positiven Grenzwerten gehören Limbo-Factory-Objekte; Nicht positive Grenzwerte vergleichen die Größe mit beiden Zählern und Null blockiert den Typ. Das Erreichen einer Obergrenze löscht die stehende Wahl, ohne den Basisplan voranzutreiben. Ein abgedecktes Gebäude kann daher den Bau behindern.

Die Marinefahrzeugauswahl von NPSE nutzt die vorhandene mobile Auswahl des Eigentümers. House Update befragt die Land- und Seekanäle der Reihe nach (`0xC33AB0`) und teilt die Harvester-Entscheidung und die Teamauswahl mit. Suggest_New_Object liest den Kanal des Produzenten (`0xC2F130`); Exit, Abbruch und Build-Limit-Ablehnung löschen die entsprechende Auswahl (`0xC33940`, `0xC33B50`, `0xC33570`). Diese Pfade erfordern die Build-Funktion `npatch`.

Der alte `[General] EnableAIBuildLimitation=yes`-Schalter wendet den gleichen Vergleich auf `BuildLimit=` an (NPExt ext173-Leser `0xC2D132`, Gate `0xC2CF67`). Der Standardwert ist „Nein“. Dies ist Kompatibilität mit dem [older NPExt release](https://ppmforums.com/topic-29537/npatch-extended-finally-released/); NPSE #359 ersetzte den globalen Schalter durch `AIBuildLimit=`. Wenn ein VERA-Regelsatz beides explizit festlegt, gelten beide Einschränkungen, bevor die Produktion beginnt. Durch das Löschen einer Auswahl wird kein unbefriedigter Bauplanknoten übersprungen und es wird auch nicht garantiert, dass der mobile Auswähler einen Typ ohne Obergrenze auswählt.

`[General] DisableParallelAIQueues=` ist standardmäßig „Nein“ und erfordert `npatch`. NPatch Extended (ext173) bedeutet den gleichen globalen Schalter `DisableAIParallelProduction=` („ob wir verhindern sollten, dass KI-Fabriken Einheiten „klonen“). Der `ReadGeneral`-Hook von ext173 erreicht den Leser bei `0xC2BDDA..0xC2BDE7`, der `Rules+0x640` schreibt, unmittelbar vor `EnableAIBuildLimitation` bei `Rules+0x641`; `0xC2D482` steuert die gleichen fünf Zähler. VERA liest zuerst den NPSE-Namen und wechselt zum ext173-Namen, wenn dieser fehlt oder nicht analysiert werden kann. Die von [PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) diskutierte Revision aus dem Jahr 2022 legt den Namen pro Typ fest; Hier wird nur `[General]` herangezogen, sodass ein Typabschnittsschlüssel ungelesen bleibt, anstatt diesen globalen Schalter anzusteuern. Der native NPSE-Reader behält das aktuelle Byte (`0xC30303..0xC3031A`); Der Regelkonstruktor setzt es auf Null (`0x66569B`). Mit „Ja“ reserviert Factory_AI einen von fünf Hausproduktionszählern vor Kompatibilität, Zuteilung und Bau (`0xC2F07C`): Flugzeuge, Landfahrzeuge, Marinefahrzeuge, Infanterie und Gebäude. Nur Fahrzeuge geteilt durch `Naval=`. Der bestehende Haus-KI-Produktionseigentümer speichert und hasht diese Zähler.

Mobile Exits werden mit ihrem nativen Klassenzulassungspräfix freigegeben, bevor eine spätere Platzierung fehlschlagen kann. Gebäudefreigabe nach erfolgreichem Unlimbo (`0xC33940`, `0xC2F184`, `0xC2F1A3`). Durch Verlassen wird das Haus des gehaltenen Objekts vor der Rückerstattung freigegeben (`0xC2EFB4`). Fehlgeschlagene Starts und PointerExpired behalten ihre Reservierung. Freigaben laufen unabhängig vom Schalter und klemmen vorzeichenbehaftete negative Zählungen auf Null, passend zu den ursprünglichen Haken.

## Originalprojekt und Autoren <a id="original-project-and-authors"></a>

VERA20K implementiert das dokumentierte Verhalten in Rust. `gamemd.exe` wird weder geladen noch gepatcht, und NPatch-Binärdateien werden nicht neu verteilt.

NPatch (NewPatch) ist eine RockPatch-basierte YR-Plattform, die von **CnCVK (VK)**, einem ehemaligen RockPatch-Entwickler, erstellt wurde. Das Projekt hat mehrere Editionen:

- **NPatch 1.00** – die Originalversion, veröffentlicht von CnCVK.
- **NPatch Extended (NPExt)** – veröffentlicht von **LH_Mouse**; Das Handbuch lautet NPExt #169 (2011) und dankt pd und CnCVK. VERAs Legacy-`EnableAIBuildLimitation`-Pfad zitiert den NPExt-Leser `ext173` (`0xC2D132`, Gate `0xC2CF67`).
- **NPatch Special Edition (NPSE)** – Installer #0020 auf der NPatch-Downloadseite von CnCVK. Das **NPSE 2.0 #359**-Handbuch und das Änderungsprotokoll wurden von **lydjjlyd** verfasst.
- **NPatch Autumn Edition (NPAE)** – Installationsprogramm Nr. 0011 auf derselben Seite.

Das NPSE 2.0-Handbuch schreibt seinen Testern **我爱二次元**, **蓝天白云fd**, **好人先昇**, **行少** und **凌敏SHOS** zu. Dieses Handbuch und seine Veröffentlichung sind die Quelle für die oben genannten `0xC3xxxx` Adressen.

简体中文:[Erweiterungsunterstützung und ursprüngliche Autoren](zh-CN/credits.md).

## Kompatibilität zwischen Erweiterungen <a id="cross-extension-compatibility"></a>

Ares, Phobos und NPatch sind orthogonal und mischbar. Ares ist in jedem Build und die Daten eines Spiels schalten es ein ([Ares](ares.md)); Die anderen beiden sind Build-Funktionen:

```sh
cargo run --release --bin vera20k --features phobos,npatch
```

Jede implementierte Funktion muss weiterhin funktionieren, wenn Ares abgespielt wird oder die anderen Funktionen kompiliert werden. Eine Kette kann vom Status einer anderen **Funktion** abhängen (z. B. einem Phobos-Schlüssel, den nur ein Phobos-Typ liest), aber sie darf nicht davon ausgehen, dass die anderen Funktionen fehlen, und sie darf den Status nicht erneut besitzen, den eine andere Funktion bereits besitzt. Wenn zwei Erweiterungen denselben nativen Standort berühren, gewinnt eine von ihnen durch nativen Vorrang und die andere behält ihren eigenen Besitzer – die Phobos-Strahlungsaktivierung ersetzt die Einzelhandelsaktivierung, wobei die Einzelhandelssubstitution für Builds beibehalten wird, denen die Fähigkeit fehlt, ist das zu befolgende Muster.

Die Build-Fähigkeit wird pro Kombination aufgezeichnet: Ein Speicherstand aus einer Kombination kann nicht in eine andere geladen werden, sodass ein gemischter Build niemals einen Speicherstand liest, der von einem Build mit einer einzelnen Erweiterung geschrieben wurde.
