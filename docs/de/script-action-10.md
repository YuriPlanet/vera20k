---
layout: default
title: "Skriptaktion 10: Freundschaftsspiele verfolgen"
lang: de
---

# Skriptaktion 10: Freundschaftsspiele verfolgen <a id="script-action-10-follow-friendlies"></a>

[English](../script-action-10.md) · [简体中文](../zh-CN/script-action-10.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


`10,0` wählt ein freundliches mobiles Objekt in der Nähe aus und koordiniert die Bewegung des Teams damit. Das Argument wird nicht verwendet. Dies ist eine Vanilla-Skript-Aktion, keine Ares-Erweiterung. Der vorhandene ScriptType-Reader und seine Schrittbegrenzung bleiben unverändert.

## Auswahl- und Mitgliederbestellungen <a id="selection-and-member-orders"></a>

Der Aktionszweig 10 von `Calc_Center` wählt eine aktive Einheit oder Infanterie außerhalb des aktuellen Teams aus, gemessen vom Listenkopf des Teams im vollständigen XYZ. Das Repräsentantenhaus des Kandidaten muss den Teambesitzer als verbündet betrachten; Dies ist richtungsweisend und kein gegenseitiger Bündnistest. Aktive Kandidaten mit einem Zustand ungleich Null müssen sich außerhalb der Schwebe befinden, es sei denn, der vorhandene Objektplatzierungsbereich ist aktiv. Zu dieser Auswahl werden keine Waffen-, Sichtbarkeits-, Spielfeld- oder Feindzielanforderungen hinzugefügt.

Einheiten werden vor der Infanterie berücksichtigt. Der Sieger wird durch einen streng kleineren Gesamt-Lepton-Abstand ersetzt, der den vorhandenen Sqrt_Approx/ftol-Helfer verwendet, nicht den exakten quadratischen Abstand. VERA verwendet eine stabile ID-Befehl innerhalb jeder Klasse. Das ausgewählte Objekt wird zum Mittelpunkt; Das nächstgelegene Feld benennt den Kopf des Teams. Ohne einen Kandidaten werden beide Felder gelöscht und nicht auf den Mittelwert des normalen Mitglieds gesetzt. Andere Skriptaktionen behalten ihr bestehendes Mittelwertverhalten bei.

Ein Freund mit gültigem aktivem Röhrenstatus steuert stattdessen seine Röhrenausgangszelle bei. Maßgebend bleiben weiterhin das bestehende Rohrregister und der Uhrwerkseigentümer; Diese Aktion erstellt keinen Durchlaufstatus. Eine veraltete/fehlende Tube-Referenz greift sicher auf das benutzerfreundliche Objekt zurück, anstatt eine ungültige Registrierung zu indizieren.

Der Handler speichert das Zentrum direkt im Fokus des Teams, behält sein Missionsziel bei und ruft dann das vorhandene `Coordinate_Move` auf. Dabei bleiben die üblichen Verbindungs-, Entlade-, Aggressive-Member- und Navigationsrichtlinien erhalten, einschließlich des Zurückgreifens auf das Missionsziel, wenn der Fokus fehlt.

Wenn das Zentrum nach der Bewegungskoordination ein Objekt ist, verwerfen aktiv verbundene Mitglieder (Flugzeuge gelten als verbunden) alle anderen Angriffsziele. Ein stationäres, bewaffnetes Mitglied, dessen aktuelle/effektive Mission „Wache“ ist, stellt „Angriff“ in die Warteschlange und empfängt das Ziel des verfolgten Objekts über den vorhandenen Klassenreihenfolge-Adapter. Der Handler ruft Commence nicht auf. Sowohl Entitäts- als auch Zellangriffsziele bleiben erhalten. Ein Röhrenausgang ist eine Zelle, sodass der Angriff-Ziel-Durchgang für dieses Ziel überhaupt nicht ausgeführt wird.

Arrival kann diesen Skriptschritt abschließen: Das gemeinsam genutzte `Coordinate_Move` setzt das Vorwärts-Flag, wenn seine gefundenen/fertiggestellten/geformten Bedingungen erfüllt sind. Für die Aktion gibt es keine zusätzliche bedingungslose Beendigung oder erzwungene Warteregel. Insbesondere bedeutet „der Handler nicht explizit abgeschlossen“ **nicht**, dass „diese Aktion niemals fortgesetzt werden kann“.

## Quellenkartierung und Anpassungen <a id="source-mapping-and-adaptations"></a>

Diese Implementierung basiert auf der früheren Arbeit des Autors in ra2-mono und wurde unter der bestehenden GPLv3 dieses Repositorys bereitgestellt. Die C#-Simulationslaufzeit wird nicht kopiert; Das Verhalten hängt mit den bestehenden Eigentümern von VERA zusammen.

| Frühere ra2-mono-Implementierung | VERA-Adaption |
| --- | --- |
| `AIScriptActionWiring.DispatchFollowFriendlies` | Aktionsabwicklung, Zentrums-/Fokusaktualisierung, gewöhnliche Mitgliederbewegung und Angriffsreihenfolge-Adapter |
| `TryFindClosestFollowFriendly` | Kandidatenauswahl in zwei Klassen, ohne das aktuelle Team, volle XYZ-Distanz und deterministische Gleichstandsreihenfolge |
| `ResolveFollowFriendlyDestination` | Vorhandenen aktiven Röhrenstatus und karteneigene Ausgangszelle lesen; keine doppelte Tunnelimplementierung |
| `TryResolveFollowFriendlyAttackTarget`, `CanMirrorFollowFriendlyAttack` | Lesen Sie das dargestellte TarCom und verwenden Sie Bewegungs-, Waffen- und Missionsabfragen anstelle von C#-Aufgaben-/Komponententypen wieder |
| `AIDecisionTraceTests` Szenen mit dem nächsten Freund, der Zielaktualisierung und dem Tube-Exit | Asset-unabhängige Rust-Regressionsszenen durch die Produktions-VM und Klassensetzer |

Die folgenden Vergleiche beziehen sich auf den Spender-Snapshot, der zuerst für diesen Port überprüft wurde. Der Mitwirkende hat anschließend den permanenten Warterückruf des Spenders als separate lokale Änderung korrigiert; Diese spätere Korrektur ist nicht Teil dieser Rust-PR.

- Der ursprüngliche C#-Fortschrittsrückruf gab immer „Warten“ zurück. VERA behält stattdessen die gemeinsame native Bewegungsabschlussbedingung bei.
- Der Spender vergleicht die genaue quadrierte Distanz. VERA verwendet seinen nativen numerischen Längenbesitzer wieder, einschließlich Bindungen ganzer Leptonen.
- Der Spender bittet den Teambesitzer um eine Allianz; Der inspizierte einheimische Zweig fragt beim Haus des Kandidaten nach.
- Der generische Busy-Task-Schutz und der Befehlsdeduplizierung des Spenders werden nicht über die bestehenden Missions-/Navigationsrichtlinien des Hosts kopiert. Bewegungsläufe vor dem separaten, bewachten, angriffsspiegelnden Pass.

Es gibt keinen neuen beibehaltenen Status, RNG-Stream, Timer, Serialisierungsfeld oder Speicherversion. Die Auswahl wird anhand bestehender maßgeblicher Einheiten und Mitgliedschaften neu berechnet. Zentrum, Fokus, Befehle und Röhrenstatus verwenden ihre aktuellen Speichereigentümer. Kandidatenscans verwenden den vorhandenen Kategoriespalten-Iterator, keine neue Weltkopie oder einen Kandidaten-Cache pro Team. Hierbei handelt es sich nicht um einen Leistungsanspruch von 20.000 Einheiten.

Der Handler selbst fügt keinen RNG-Draw-, Timer-Write- oder Detach-Aufruf hinzu. Bewegung, Missionsänderungen, Zielaktualisierungen und Zielbereinigung laufen über ihre bestehenden Eigentümer und behalten die dokumentierten Einschränkungen dieser Eigentümer bei. Insbesondere wird die unvollständige Linked-Effect-, C4- und Ivan-Bereinigung des Shared Target Setter durch diese Aktion nicht behoben oder neu nachgewiesen.

## Beweisgrenze <a id="evidence-boundary"></a>

Referenzen auf Befehlsebene: `Calc_Center` Aktion-10-Arm `0x006EAF13..0x006EB1B2`, Aktionshandler `0x006EDB50..0x006EDC6B`, Versand `0x006E9832..0x006E984A`, gerichtete Hausabfrage `0x004F9A50` und gemeinsamer Bewegungsabschluss `0x006EBF25..0x006EBF45`. Der Mitwirkende überprüfte seine vorhandene gespeicherte Demontage eines lokalen `gamemd.exe` und die Anweisungen zur Koordinatengröße bei `0x0041C380`. Hierbei handelt es sich um statische Beweise auf Befehlsebene, nicht um einen neu erfassten Vergleich einer ausführbaren Einzelhandelsdatei. Der lokale Dump wird nicht als Repository-Artefakt hinzugefügt.

`follow_friendlies_tests.rs` übt die Rust-Produktionspfade unter Verwendung synthetischer Regeln ohne proprietäre Assets aus. Diese Prüfungen stellen keine vollständige Einzelhandels-/Ares-Parität, keine native Klassen-Array-Slot-Wiederverwendungsreihenfolge, keine Dummy-Zellen-Identität außerhalb der Karte oder keine Live-Gameplay-Akzeptanz sicher. Tube-Referenzen verwenden das validierte `TubeId` des Hosts, anstatt die Kürzung des ursprünglichen Signed-Byte-Index für übergroße Register zu reproduzieren.
