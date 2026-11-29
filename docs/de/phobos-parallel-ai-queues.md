---
layout: default
title: "Optionale Phobos-KI-Klongrenzwerte pro Kategorie"
lang: de
---

# Optionale Phobos-KI-Klongrenzwerte pro Kategorie <a id="optional-phobos-per-category-ai-clone-limits"></a>

[English](../phobos-parallel-ai-queues.md) · [简体中文](../zh-CN/phobos-parallel-ai-queues.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Mit diesen Schlüsseln kann ein Rechnerhaus parallel geklont werden, mit Ausnahme der Kategorien oder TechnoTypes, die Sie ausschließen. Sie funktionieren in jedem Build: Eine `ForbidParallelAIQueues`-Taste in den Regeln, im Modus oder auf der Karte schaltet Phobos für das Spiel ein ([the Phobos switch](phobos.md#the-phobos-switch)), und ohne Phobos läuft nichts davon. `AllowParallelAIQueues`, das auch Ares liest, schaltet es nicht ein.

```ini
[GlobalControls]
AllowParallelAIQueues=yes          ; boolean, default yes
ForbidParallelAIQueues.Infantry=no ; boolean
ForbidParallelAIQueues.Vehicle=no  ; boolean
ForbidParallelAIQueues.Navy=no     ; boolean
ForbidParallelAIQueues.Aircraft=no ; boolean
ForbidParallelAIQueues.Building=no ; boolean

[SOMETECHNO]                       ; TechnoType
ForbidParallelAIQueues=false       ; boolean
```

Die Tags gelten, es sei denn, `AllowParallelAIQueues=no`: Phobos setzt das Gate standardmäßig auf „Ja“ und Ares dokumentiert `no` als den Schalter, der das KI-Klonen stoppt. Bei geöffnetem Tor beansprucht das erste Fabrikgebäude einer Kategorie den Platz des Hauses. Ein zweites Gebäude derselben Kategorie beginnt nicht mit dem Bau, solange `ForbidParallelAIQueues.<Category>` für diese Kategorie festgelegt ist oder während die aktuelle Auswahl des Hauses für diese Kategorie (`Producing*TypeIndex`) `ForbidParallelAIQueues=yes` hat. Eine Einheit, ein Infanterist oder ein Flugzeug, die ihre Fabrik verlässt oder eine verbotene Kategorie/einen verbotenen Typ aufgibt, gibt den Platz frei, ebenso wie die Entfernung des Gebäudes, in dem er sich befindet (verkauft, zerstört oder nicht eingesetzt, ungenutzt oder nicht). Eine platzierte Struktur behält den Gebäudeplatz: Der Hook des Gebäudeausgangs (0x44531F) wird nie erreicht, da der Ausgang die Gebäudeauswahl des Hauses zu Beginn auf -1 setzt (0x444F3F) und der Vergleich vor dem Hook (0x44531B) dann fehlschlägt.

Quelle: `RulesExt` liest `src/Ext/Rules/Body.cpp` ein, der TechnoType liest `src/Ext/TechnoType/Body.cpp`, `src/Ext/Building/Hooks.Production.cpp` (0x4401BB, 0x4502F4, 0x4CA07A, 0x444119, 0x444131, 0x443CCA, 0x44531F) und `HouseExt::OnDetach` in `src/Ext/House/Body.cpp`, was die `AnnounceInvalidPointer` Hook (0x7258D0, `src/Phobos.Ext.cpp`) greift nach einem entfernten Gebäude.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/phobos_parallel_ai_queues.rs` – die `[GlobalControls]`-Lesungen und die Kategorieabfrage.
- `rules/phobos_switch.rs` – ob Phobos (`RuleSet::phobos`) spielt, was `RuleSet::parallel_ai_queues_act` für jeden Hook unten zu Ares' Gate hinzufügt.
- `rules/ruleset.rs` – Projektions- und Konfigurations-Hash.
- `rules/object_type.rs` – pro Typ `ForbidParallelAIQueues=`.
- `sim/ai_base_building.rs` – der Fabrikplatz pro Haus pro Kategorie, den auch die seriellen Warteschlangen von Ares unter `AllowParallelAIQueues=no` verwenden ([ares-building-house-hooks.md](ares-building-house-hooks.md)); Das Tor lässt nur einen der beiden in einem Spiel agieren.
- `sim/production/factory_ai.rs` – das Starttor.
- `sim/production/production_queue.rs` – die vorläufige Freigabe des Einheiten-/Infanterie-/Flugzeugausgangs, bevor FreeRadio und Platzierungsversuche wiederholt werden.
- `sim/production/factory_lifecycle.rs` – die Abbruchfreigabe.
- `sim/world/lifecycle/pointer_expiry.rs` – die Entfernungsfreigabe in der Pointer-Expiry-Broadcast.

## Reste <a id="residuals"></a>

- Die Typprüfung liest die nativen `Producing*TypeIndex` Auswahlfelder. Builds ohne NPSE behalten die übliche gemeinsame Einheitenauswahl für Land- und Marinefabriken bei, sodass die Produktüberprüfung eines Marineherstellers diesen gemeinsamen Slot verwendet.
- Der Hook für die Neuzuweisung der primären Fabrik beim Freidocken des Flugzeugs (0x4401BB) ist inaktiv, da VERA bei vollständigen Docks keinen AI-Schalter für die primäre Fabrik hat.
