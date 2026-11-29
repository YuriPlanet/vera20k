---
layout: default
title: "Optionales Überleben im Ares-Haus"
lang: de
---

# Optionales Überleben im Ares-Haus <a id="optional-ares-house-survival"></a>

[English](../ares-house-survival.md) · [简体中文](../zh-CN/ares-house-survival.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Wenn in einem Spiel Ares ([Ares](ares.md)) gespielt wird, führt jeder Build diese Multiplayer-Defeat-Rule-Erweiterung aus. Andere Spiele behalten die im Einzelhandel erhältliche `BaseUnit`-Summe mit drei Einträgen und den ursprünglichen normalen Spielzählertest bei. Es ist keine Ares-DLL geladen.

```ini
[General]
BaseUnit=MCVA,MCVB,MCVC,MCVD

[IMPORTANTUNIT]
KeepAlive=yes

[DECORATION]
KeepAlive=no
```

Registrieren Sie die Beispieltypen normal. In einem Spiel, in dem Ares gespielt wird, trägt jedes verfolgte Objekt zum beibehaltenen KeepAlive-Zähler seines Hauses bei. Ein nicht gesetzter Schlüssel ist standardmäßig „true“ für ein Gebäude, das weder „Insignificant“ noch „DontScore“ ist, einschließlich einheitsartiger aufgestellter Gebäude; Andere Klassen haben standardmäßig den Wert „false“. Ein expliziter boolescher Wert überschreibt diesen Standardwert auch bei ausgeschlossenen Typen. Der gemeinsam genutzte 2048-Byte-Leser behält fehlende, leere und ungültige Eingaben über alle erreichten Regeldurchgänge hinweg bei. `none` ist explizit falsch; `<none>` löscht keinen vorherigen Wert.

Durch Bau/Zerstörung und Eigentumsübertragung wird die Zählung durch den bestehenden HouseTracking-Eigentümer aktualisiert. Limbo allein entfernt den Beitrag nicht. Der signierte Zähler wird umgebrochen und übersteht das Speichern/Laden in Rust, ohne aus den überlebenden Objekten neu erstellt zu werden. Konstruktorgebundene Typfakten behalten die übereinstimmende Entfernungseingabe bei; Produktionstypen sind während dieses ausgewählten Übereinstimmungspfads unveränderlich. Live-Typmutationen oder das erneute Lesen von INI, während Objekte am Leben bleiben, fallen nicht in den Geltungsbereich. Snapshot-Schema473 lehnt ältere Positionsdatensätze ab; Der vorhandene Capability-Header lehnt modusübergreifende Lasten vor der Simulationsdekodierung ab.

Das Multiplayer-Gate behält seine Ausschlüsse für Einzelhandelskampagne, Frame, besiegte und passive Häuser bei. Dann bleibt jeder Spielmodus aktiv, wenn KeepAlive ungleich Null ist. Ansonsten:

- Kurzes Spiel scannt die gesamte geordnete `BaseUnit`-Liste; Jede verfolgte UnitType-Zählung ungleich Null ist ausreichend. Zählungen werden nicht hinzugefügt. Ein Schwebe-MCV zählt immer noch.
- Im normalen Spiel werden die Gesamtwerte der aktiven Einheiten, Infanterie und Flugzeuge separat überprüft. Eine Klasse mit einer Gesamtsumme ungleich Null muss ein eigenes Objekt außerhalb der Schwebe oder eines mit einer zugewiesenen ParasiteClass enthalten. Health und BuildRefinery sind keine Tore.

`KeepAlive=no` ändert den Gegenbeitrag dieses Objekts; Es schließt einen MCV von `BaseUnit` oder ein mobiles Objekt nicht vom normalen Spielscan aus. Ein nicht erfülltes Tor verwendet die vorhandene Blowup_All- und dann die MPlayer_Defeated-Kette.

[Native controls](../tools/spatial_oracle/ares_house_survival.md) Dokumentieren Sie die Grenzen des ausgeführten Ares3.0-Readers, der Nachverfolgung, des Überlebens und des Retained-Field-Streams. Die Rust-Prüfungen verbrauchen diese Ausgaben und führen separat normale Erstellung, Erfassung, Limbo, Löschung, Regelwiederherstellung und Snapshot-Hashing durch. Hierbei handelt es sich um begrenzte Komponenten- und Integrationsprüfungen, nicht um vollständige Ares, natives SAV-Format oder Downstream-Death/Scheduler-Parität.
