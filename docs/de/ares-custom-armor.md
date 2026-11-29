---
layout: default
title: "Optionale individuelle Ares-Rüstung für gewöhnliche Waffen"
lang: de
---

# Optionale individuelle Ares-Rüstung für gewöhnliche Waffen <a id="optional-ares-custom-armor-for-ordinary-weapons"></a>

[English](../ares-custom-armor.md) · [简体中文](../zh-CN/ares-custom-armor.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, das `ares.mix` ausliefert, registriert `[ArmorTypes]`, bindet Objektnamen `Armor` und liest Sprengkopf `Versus.<name>` sowie seine Schalter `.ForceFire`, `.Retaliate` und `.PassiveAcquire` in jedem Build ([Ares](ares.md)). Andere Spiele behalten die ursprünglichen elf Rüstungsnamen und den rohen nativen Verses-Reader bei.

Das beibehaltene Regelregister ist Eigentümer des bestellten Rüstungskatalogs. Jeder verarbeitete Typ besitzt seinen Rüstungsindex; Jeder Sprengkopf besitzt seinen unabhängigen Ares-Vers-Vektor. RuleSet legt unveränderliche Prognosen offen, und gewöhnlicher Schaden, Schätzungen, Waffenauswahl, Feuerzulassung, Vergeltung, Bedrohungsbewertung und Geländeempfänger lesen die gleichen effektiven Sprengkopf-/Panzerungsaufzeichnungen. Das ursprüngliche Rohsprengkopf-Array wird nicht aus dem unabhängigen Vektor von Ares bevölkert.

Alle Rüstungsnamen werden zugewiesen, bevor die Standardwerte gelesen werden. Neu angehängte Einträge erben die bereits angewendeten Überschreibungen eines früheren Eintrags. Eine Vorwärtsreferenz übernimmt ihren eigenen Fallback, wenn ihr Ziel nicht initialisiert wurde. Bei ausgelassenen Lesevorgängen bleiben frühere Datensätze erhalten. Definitionsverlauf und gebundene IDs gehen in den Simulationskonfigurations-Hash ein. Das Snapshot-Schema 462 speichert die geänderten beibehaltenen Regeldatensätze und lehnt ältere Positionslayouts ab. Der Metadaten-Header des Ares-Modus beginnt weiterhin bei Schema 459.

Die [57 original-instruction controls](../tools/rules_oracle/ares_armor.md) gebundenen Parser-Flags, Vererbung, Waffenzulassung und numerische Schadensergebnisse. Rostregressionen verbrauchen diese Goldens und üben Produktionsregeln und normale Verbraucher aus. Die bereitgestellten CRT-Konvertierungs- und Laufzeitdienste, der vollständige DLL-Start, vollständige Effektlebenszyklen und die Parität ganzer Mods bleiben außerhalb dieser Beweise. Diese Funktion implementiert weder EMP noch AttachEffect. Es sind keine Mod-Regeln, Assets, Ressourcenextraktion oder Installationsadapter enthalten.
