---
layout: default
title: "Optionale NPBUG-Bugfix-Erweiterung"
lang: de
---

# Optionale NPBUG-Bugfix-Erweiterung <a id="optional-npbug-bug-fix-extension"></a>

[English](../npbug.md) · [简体中文](../zh-CN/npbug.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


NPBUG ist VERA20Ks eigene Opt-in-Kompatibilitätserweiterung. Es sammelt Gameplay-Korrekturen, die aus dem Bugfix-Changelog von NPExt (NPatch Extended) übernommen wurden: Jede Kette behebt einen Fehler, den das ursprüngliche Spiel aufweist, sodass die Aktivierung von NPBUG eine bewusste, dokumentierte Abweichung vom nativen Verhalten und keine Paritätsbehebung darstellt.

Die Erweiterung existiert, weil es sich bei den Berichten um Kompatibilitätskandidaten und nicht um VERA-versus-retail-Mängel handelt – der Bestand und seine Richtlinien sind in [#3024](https://github.com/YuriPlanet/vera20k/issues/3024) verfügbar. Builds ohne diese Funktion behalten jeden nativen Pfad und seine angehefteten Goldens bei, mit zwei bewussten Ausnahmen in jedem Build: Eine Kriegsfabrik, die beim Herauslassen einer Einheit erobert wurde, lässt sie trotzdem heraus ([#3593](https://github.com/YuriPlanet/vera20k/issues/3593)), und ein `Crashable=` Transportmittel wie der am Boden zerstörte Night Hawk lässt seine Passagiere heraus, anstatt sie zu töten ([#2958](https://github.com/YuriPlanet/vera20k/issues/2958)).

Aktivieren Sie es explizit:

```sh
cargo run --release --bin vera20k --features npbug
```

Die Funktion wird zu `rules::NPBUG_ENABLED` kompiliert. Eine mit NPBUG aufgezeichnete Speicher- oder Netzwerksitzung kann ohne NPBUG nicht geladen werden oder einem Build beitreten, was den anderen Funktionen entspricht (`RulesCompatibility`).

## Ketten <a id="chains"></a>

Jeder implementierte Fix zeichnet sein Problem, das NPExt-Änderungsprotokollelement, das er übernimmt, und die native Site, auf der sich der Fehler befindet, neben dem Rust auf, der ihn ändert. Die Abschnitte folgen den Verhaltensketten von #3024. Das Fähigkeitsgerüst fügt noch kein Verhalten hinzu.

### Regeln und wiederholte INI-Lesevorgänge <a id="rules-and-repeated-ini-reads"></a>

### Superwaffe und KI-Strategie <a id="superweapon-and-ai-strategy"></a>

### Kampfziel, Befehl, Feuer- und Schadensberechtigung <a id="combat-target-order-fire-and-damage-eligibility"></a>

### Waffe, Welle und Projektilquelle, Weg und Reichweite <a id="weapon-wave-and-projectile-source-path-and-range"></a>

### Gebäudeplatzierung, Bau, Wirtschaft und Sensoren <a id="building-placement-construction-economy-and-sensors"></a>

### Bewegung, Absturz, Auswurf, Garnison und Lebenszyklus <a id="movement-crash-ejection-garrison-and-lifecycle"></a>

### Gefangennahme, Gedankenkontrolle, Hebung und Vergeltung <a id="capture-mind-control-lift-and-retaliation"></a>

### UI-, Präsentations-, Audio- und Szenario-Lebensdauer <a id="ui-presentation-audio-and-scenario-lifetime"></a>
