---
layout: default
title: "Kompatibilität mit Spielerspeichern"
lang: de
---

# Kompatibilität mit Spielerspeichern <a id="player-save-compatibility"></a>

[English](../save-compatibility.md) · [简体中文](../zh-CN/save-compatibility.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Das Standard-Desktopspiel unterstützt Spielerspeicherungen ab Version 0.3.8. Ein passender Speichervorgang erfolgt über den normalen Loader. Wählen Sie für ein unterstütztes älteres Layout die Datei in einem der Lademenüs aus und wählen Sie „Konvertieren“. Der Speicherdialog wird geöffnet. Der leere Steckplatz ist ausgewählt und die ursprüngliche Beschreibung kann bearbeitet werden. Erstellen Sie damit einen neuen Slot oder wählen Sie einen kompatiblen Speicher aus und bestätigen Sie das Überschreiben. Ältere Speicherungen bleiben als Referenz sichtbar. Bei der Konvertierung wird das Original gesichert und das Ergebnis in der Ladeliste ausgewählt. Wählen Sie „Laden“, um das Spiel fortzusetzen. Nachdem ein Überschreiben während der Konvertierung bestätigt wurde, kann der vorherige Inhalt des Zielslots von `saves/backups/replaced/` wiederhergestellt werden.

Das Laden erfordert die vom Speichern verwendeten Ressourcen. Bei einer konvertierten Speicherung bleiben die gespeicherten verarbeiteten Regeln erhalten, jedoch nicht der Regelauszug des alten Autors: Er wird mit den Regeln und Assets geladen, über die dieses Spiel verfügt, und beim nächsten normalen Speichern wird der aktuelle Auszug aufgezeichnet. Ein Spielstand aus einem modifizierten Spiel sollte mit der gleichen installierten Mod konvertiert werden.

## Ändern des Speicherformats <a id="changing-the-save-format"></a>

Vergleichen Sie Quelle und Ziel mit `snapshot-layout --describe`, um die gespeicherten Felder, Typen und der Befehl der Enum-Varianten anzuzeigen. Überprüfen Sie auch deren Bedeutung, da benachbarte Versionen sowohl die Layout-ID als auch die Beschreibung gemeinsam nutzen können. Eine Änderung am Regel-Digest erfordert keinen Konvertierungsschritt: Konvertierte Speicherungen tragen `CONVERTED_RULES_HASH` und überspringen den Vergleich.

Bewahren Sie die Eingaben der veröffentlichten Autoren im [release fixtures](../tools/save_compatibility/fixtures/README.md) auf. Fügen Sie eine eingefrorene Datei vom neuen Writer hinzu, wenn sich der Umschlag oder das Layout ändert. Notieren Sie die Versions- oder Vorabversionsrevision, die Build-Konfiguration und den Reproduktionsbefehl. Registrieren Sie diese Datei und ihre Drahtidentität in [the matrix](../src/app/persistence/release_save_tests.rs). Behalten Sie die älteren Zeilen und vergleichen Sie sie jeweils mit dem neuen Build. Geben Sie jeder Veröffentlichung eine eigene Zeile, auch wenn der Autor das Layout mit einer früheren Veröffentlichung teilt.

Um die Bedeutung eines Felds zu ändern, fügen Sie einen Speicherstand hinzu, der diesen Status enthält, und prüfen Sie, was er nach dem Laden tut. Für eine Änderung innerhalb eines optionalen oder wiederholten Werts behalten Sie sowohl einen leeren als auch einen ausgefüllten Fall vom historischen Autor bei. Beispiele in der Matrix sind eine Geschwindigkeitsänderung in der Warteschlange, die im nächsten Frame wirksam wird, und eine Einheit, die einen Kartentunnel mit wiederhergestellter Zellenmitgliedschaft verlassen muss. Das v0.4.0-Glow-Gehäuse bewahrt ein aktives und ein abgelaufenes AlphaShape auf. Die Konvertierung setzt ihre Animations-Listener-Flags auf „false“, behält ihre Positionen und Eigentümer bei und ermöglicht, dass beim nächsten Häkchen nur das abgelaufene Leuchten entfernt wird. Die normale v0.4.0-Speicherung deckt die leere Sammlung ab. Der Vorabversionsautor bei `eb05f451e` verwendet das Layout `0xFD54FFFF`. Die gespeicherten Objektbilder stammen aus der Zeit vor der ART-Flagge des alternativen Theaters und werden bei deaktivierter Flagge konvertiert. Das Layout des Autors `41f140f93` `0xCB545137` stammt aus der Zeit vor dem festen Deckniveau der hohen Brücke und dem EMP-Spin von Fly; Seine Brückenzellen lassen sich ohne festes Deck umwandeln. Das Layout des Autors `6d6caa108` `0xCADF6067` stammt aus der Zeit vor einer Karte von House's Ares `Degrades=`; Seine Kammern konvertieren mit niemandem und behalten die Antwort ihres Landes bei. Das Layout des Autors `ffe8b25af` `0xD6C75D57` stammt aus der Zeit vor der Feuersturm-Eiskette; Seine Welten verwandeln sich ohne Eis. Das Layout des Autors `93ab2ce86` `0xAFC7F643` stammt aus der Zeit vor der bevorstehenden Geländebeule; Es wird konvertiert, ohne dass etwas aussteht. Das Layout des Autors `06789b62b` `0x82C32EA4` stammt aus der Zeit vor den Napfschnecken der Tiberian Sun; seine Objekte konvertieren mit none. Das Layout des Autors `8d55b4a73` `0xF6127DC1` stammt aus der Zeit vor BounceSound und ExpireSound von Tiberian Sun; Seine Animationstypen werden ohne Ton konvertiert. Das Layout des `8852f7a76` Autors `0x9441E8D8` stammt aus der Zeit vor den Feuerversätzen der Kratos-Infanterie. Seine Paraden werden umgewandelt, wenn Kratos ausgeschaltet ist, während diese Spiele gespielt werden. Das Layout des Autors `bc55c35e7` `0x9F1BD701` stammt aus der Zeit vor den Netzen der Tiberian Sun; seine Infanterie konvertiert ohne Netz. Der `30e9a0f38` Writer behandelt das direkte Laden des Layouts `0xF215BF3A`.

Führen Sie mit diesem Befehl die Menü- und Kompatibilitätstests aus.

```sh
python -m tools.cargo_run -- test --locked -p vera20k --no-default-features --lib app::persistence::resource_load::release_save_tests:: -- app::persistence::save_write_tests:: ui::shell::saved_file_input:: i18n::tests::shipped_languages_are_complete
```

Die Tests verwenden weiterverteilbare, verfasste Daten. Sie üben das Desktop-Repository und -Backup, die normale GPU-unabhängige Vorbereitung der Ressourcen und der gespeicherten Welt, die laufende Simulation, den aktuellen Writer und einen zweiten Kalt-Restore aus. Das Hochladen und Rendern von Präsentationen kann im Spiel separat durchgeführt werden.

Um das Versandlayout sowie das in der ausführbaren Testdatei kompilierte zu überprüfen, erstellen Sie die Standard-Binärdatei `snapshot-layout` ohne Testfunktionen und setzen Sie `VERA20K_STOCK_WRITER_LAYOUT` auf ihre Ausgabe; Der Test vergleicht es dann mit dem neuesten eingefrorenen Speicher.
