---
layout: default
title: "Optionale Funktionen"
lang: de
---

# Optionale Funktionen <a id="optional-capabilities"></a>

[English](../capabilities.md) · [简体中文](../zh-CN/capabilities.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Die Engine liefert optionale Feature-Flags, die kein Standard- oder Release-Build kompiliert: `phobos`, `npatch`, `npbug` und die Diagnose-Builds (`debug-tools`, `telemetry-dashboard`, `perf`). Sie sind orthogonal und mischbar (`--features phobos,npatch,npbug`); Eine implementierte Fähigkeit muss mit den anderen Anwesenden zusammenarbeiten, ohne davon auszugehen, dass sie abwesend sind. Ares gehört nicht dazu: Jeder Build enthält es und die Daten eines Spiels schalten es ein ([Ares](ares.md)). Eine Flagge, die nichts kompiliert, ist eine Lücke, die darauf wartet, von demjenigen gefunden zu werden, der sie zuerst versucht – diese Lücke wird als #2798 verfolgt, und #2789 (`telemetry-dashboard` für einen Tag nicht erstellbar von `main`) ist das, was sie kostet. `npbug` ist VERA20Ks eigene Opt-in-Bugfix-Erweiterung ([docs/npbug.md](npbug.md)).

## Die eine Liste <a id="the-one-list"></a>

Die Fähigkeitsliste existiert in `tools/capability_tests.py` und nirgendwo sonst: `CAPABILITIES` benennt jedes Flag mit seinen Frachtfunktionen und wie es ausgeführt wird, und `COMBINATIONS` benennt die Mischungen, die von der Kompilierung abgedeckt werden. Das Hinzufügen einer Funktion zu `Cargo.toml` ohne Registrierung schlägt bei `tools/tests/test_capability_tests.py` fehl, das der Funktionsworkflow ausführt, bevor er etwas kompiliert (die Python-Suite `python-tools.yml` führt dieselben Schutzfunktionen aus, ist jedoch manuell), sodass ein anderes Flag die Abdeckung nicht stillschweigend überspringen kann. Der CI-Workflow `.github/workflows/capability-tests.yml` führt den Befehl `check` der Registrierung täglich um 03:17 UTC beim letzten `main`-Commit aus. Es kann auch manuell über GitHub Actions gestartet werden. Der Wächter prüft auch `src/Cargo.toml`: Kernfunktionen müssen über eine registrierte Clientfunktion oder deren Testabhängigkeit aktiviert werden.

## Ausführen einer Funktion <a id="running-one-capability"></a>

```
python -m tools.capability_tests list                        # the registry
python -m tools.capability_tests test phobos                 # full suite, phobos on
python -m tools.capability_tests test phobos -- --test-threads=8
python -m tools.capability_tests focus phobos                # dedicated modules only
python -m tools.capability_tests build npatch                # compile coverage only
python -m tools.capability_tests check                       # the CI sequence
```

`test` ist der vollständige Lauf: Die eigenen Tests der Funktion sind in allgemein benannten Modulen enthalten, sodass keine Modulauswahlliste erschöpfend sein kann. `focus` ist der schnelle Durchlauf der Module, die dieser Funktion gewidmet sind; seine Selektoren sind beratend. Lokale Builds verwenden `tools/cargo_run.py` für die Build-Koordination. GitHub Actions-Jobs verwenden einfach `cargo`, da sie keine kooperierenden Arbeitsbäume haben; Legen Sie `CARGO_TARGET_DIR` fest, um einen lokalen Cache freizugeben.

Die Suiten weisen derzeit Fehler auf, die vor dieser Abdeckung liegen, daher läuft `check` in CI mit `--soft-tests`: Bibliothek und Testkompilierung/-verknüpfung bleiben blockiert, und Cargo fährt mit der anderen Kiste fort, wenn die Tests einer Kiste fehlschlagen. Suite-Fehler werden anhand des Funktionsnamens gemeldet, ohne dass der Job beim Eintreffen rot wird. Löschen Sie das Flag, sobald die Liste leer ist (`tools/tests/test_capability_tests.py` pinnt beide Verhaltensweisen, sodass das Flag einen Kompilierungsfehler nicht stillschweigend verschlucken kann).

## Testkarten <a id="test-maps"></a>

Für wiederholbare Kartenläufe enthält `tests/maps/` einen kleinen festgeschriebenen Satz speziell erstellter Formen, eine pro Szenario, das die Engine beweisen muss, wobei jede byteidentisch durch den `tools.scale_map`-Befehl und seine Eintragsdatensätze regeneriert wird (gepinnt durch `tools/tests/test_test_map.py`). Ein Einstiegspunkt führt sie aus:

```
python -m tools.run_test_map list
python -m tools.run_test_map flat                     # headless march run
python -m tools.run_test_map match --ticks 300        # headless match run
python -m tools.run_test_map battle --ticks 900       # headless battle: [the scale benchmark](scale-benchmark.md) in small
python -m tools.run_test_map flat --interactive       # launch the client on the map
```

Die Regeln und Archive stammen weiterhin von der Einzelhandelsinstallation über `RA2_DIR`; Für diese Läufe sind die losen Karten nicht erforderlich. Bestehende Tests, die Einzelhandelskarten benennen, benötigen diese Dateien weiterhin. Kartennamen funktionieren auch nach einem expliziten Unterbefehl `play`. Builds verwenden `tools/cargo_run.py` und starten dann die aufgezeichnete Binärdatei, nachdem die Build-Sperre aufgehoben wurde. Für interaktive Läufe wird das Profil `fast` verwendet. Interaktive Vorschauen beginnen mit einer kleinen YR-Einheit, einschließlich eines MCV, sodass die leere Karte spielbar bleibt. Stellen Sie `RA2_DEBUG_SPAWN_UNITS` ein, um eine andere Kraft oder einen anderen Typ für einen anderen Regelsatz auszuwählen.
