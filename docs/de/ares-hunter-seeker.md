---
layout: default
title: "Ares HunterSeeker-Start"
lang: de
---

# Ares HunterSeeker-Start <a id="ares-hunterseeker-launch"></a>

[English](../ares-hunter-seeker.md) · [简体中文](../zh-CN/ares-hunter-seeker.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, das `ares.mix` ausliefert, erkennt `Type=HunterSeeker` und liest seine Erweiterungsschlüssel in jedem Build ([Ares](ares.md)); Bei anderen Spielen ist das nicht der Fall.

Der Starthandler folgt dem installierten Ares `SW_HunterSeeker::Activate` (`0x10072850`) und seinem Build-Callback (`0x10072190`). Die Konfiguration verbleibt beim bestellten Regelprozessor; Generierte Einheiten nutzen die vorhandenen Bau-, Platzierungs-, Missions-, Ziel- und Aufräumbesitzer.

- `HunterSeeker.Type` benennt einen vorhandenen VehicleType. Ein nicht gesetzter/Null-Wert verwendet den `HunterSeeker`-Zeiger der auslösenden Seite. Unbekannte Skalarnamen behalten einen früheren Wert; Der Leser weist keinen fehlenden Typ zu.
- `HunterSeeker.Buildings` benennt vorhandene BuildingTypes. Eine leere Liste verwendet `[SpecialWeapons] HSBuilding`. Gebäude werden in der beibehaltenen Bauordnung des Hauses besichtigt. `SW.MaxCount` ist standardmäßig eins und zählt erfolgreiche Platzierungen; Ein negativer Wert hebt dieses Zähllimit auf. Fehlgeschlagene Konstruktoren werden verworfen.
- `Action` wird auf „Keine“ gesetzt. Direktklicks werden sofort ohne Zielcursor gestartet. Der übliche automatische Zielmodus ist HunterSeeker. Manuelle/automatische Richtlinie, Aufladung und Präsentation nutzen die gemeinsamen Superwaffenbesitzer.
- Jede erzeugte Einheit behält ihr Feuerhaus und ihre Superwaffenidentität für die Zielerfassung und -rettung. Fliegenlokomotoren erfassen mithilfe des gemeinsamen Zielsetzers und des Szenario-RNG ein erstes geeignetes Ziel. Die Erfassungsmethode anderer Lokomotiven bleibt ein No-Op. Erntehelfer erhalten Gebietsschutz, andere greifen an.
- `HunterSeeker.RandomOnly`, die gemeinsamen Effektmasken und `HunterSeeker.Ignore` steuern den anfänglichen Zielpool. „Ignorieren“ wird über geordnete Lesevorgänge hinweg beibehalten und nimmt am Simulationskonfigurations-Hash teil.
- Die erfolgreiche Aktivierung geht der Abrechnung der Verlängerungsgebühr voraus, nach dem üblichen `SWTypeExt::Launch` (`0x10032ED0`). Ein Start ohne nutzbares Gebäude verbraucht immer noch die Bereitschaft, zahlt aber nicht die Gebühr. GenericWarhead und UnitDelivery verwenden dieselbe Aktivierungs-/Abrechnungsgrenze.
- `EVA.Ready`, `EVA.Activated` und `EVA.Detected` werden anhand des festen EVAMD-Katalogs in Lesereihenfolge aufgelöst. Unbekannte spätere Namen behalten die frühere Bindung; explizit „none“ wird gelöscht, es sei denn, dieser Name ist selbst registriert. HunterSeeker ist standardmäßig auf `EVA_HunterSeekerReady`, `EVA_HunterSeekerLaunched` und `EVA_HunterSeekerDetected` eingestellt; Nicht registrierte Standardeinstellungen sind stumm. „Ready“ ist lokal, die Erkennung nutzt das vorhandene feindliche Gebäudetor und der Start nutzt die EVA-Stimme des Zuhörers. Der in der Warteschlange befindliche Bereit-Eintrag wird nach dem allgemeinen Ton entfernt. GenericWarhead und UnitDelivery teilen diese Leser und Wiedergabekonsumenten; Lagerumgeleitete Superwaffen behalten ihre bestehenden Ankündigungspfade bei.

Dies ist ein lokaler Start- und Erstaufnahmehafen sowie drei Haken des Fluges (`Ext/Techno/Hooks.HunterSeeker.cpp`):

- Höhenschritt (`FlyRuntime::step_height`): Eine `HunterSeeker=` Fliege, die kein Landungsschiff ist, steigt beim Start bei `HunterSeeker.EmergeSpeed` und ansonsten bei `.AscentSpeed` (1004D930, Haken 0x4CDE64) und sinkt bei `.DescentSpeed` (1004DA20, Haken 0x4CDF54), jeweils begrenzt durch die verbleibende Distanz. Die TechnoType-Schlüssel (Nullable<int>, `rules::ares_techno_type`) greifen auf `[General] HunterSeekerAscentSpeed`, `DescentSpeed` und `EmergeSpeed` (Valueable<int>, 0, LoadAfterTypeData 1002A800) zurück.
- Landung (1004D8A0, Hook 0x4CE85A, `sim::world::fly_landing`): Ein HunterSeeker landet nie. Ohne ein Ziel führt sein Landing-Callback die oben genannte Erfassung aus; Bei Erfolg stoppt die Fliege die Landung und nimmt die Flughöhe des Typs ein. Der Jäger trennt seinen ersten Funkkontakt, stellt den Angriff in die Warteschlange und startet ihn.

Der Rest des Fluges (`Ext/Techno/Hooks.HunterSeeker.cpp`, `sim::hunter_seeker`):

- Prozess (1004D7A0, Hook 0x4CCB84, vor der Prüfung der Warteschlangenmission): Ein Jäger lässt ein Techno-Ziel fallen, das das Spielfeld verlassen hat, mit einem Eisenvorhang versehen ist oder gerade herausgezogen wird (Assign_Target(NULL)) und führt ohne Ziel den Reacquire-Block des Landungsrückrufs aus.
- Zielaktualisierung (1004DA90, Haken 0x4CD9C8, in UpdateFlightMotion): Das Ziel der Fliege folgt den GetCoords des Ziels, die auf den Zellenboden angehoben sind, und die Gehäuse- und Turmverkleidungen rasten darauf zu. Die Röhrenkoordinate eines Ziels in einem Tunnel wird nicht dargestellt.
- Horizontaler Schritt (1004DC30, Haken 0x4CF3D0): Innerhalb von `HunterSeeker.DetonateProximity` (sonst `[General]`) seines Ziels detoniert ein Jäger mit einem Techno-Ziel: Das Ziel, dann der Jäger, nimmt den Schaden und den Sprengkopf der Waffe 0 (ReceiveDamage, IgnoreDefenses), dann blinkt der C4 und Apply_area_damage beim Jäger, und der Schritt gibt 0 zurück. Innerhalb von `.DescendProximity` FlightLevel vermischt sich von die Flughöhe des Typs bis zum Z des Ziels (mindestens 10); Weiter blickt es entlang seiner Ausrichtung 10 Zellen nach vorne und steigt über höherem Boden auf seine Flughöhe zurück. Der Blickwinkel verwendet den koordinatenorientierten Kernel der Engine (`facing16_between`), der sich um eine binäre Winkeleinheit von der DirStruct-Konvertierung von YRpp unterscheiden kann.
- Verlassen der Karte (1004E050, Hook 0x4D8D95, PerCellProcess-Ausgang): Der Jäger trifft sein Techno-Ziel mit Waffe 0 vor seinem UnInit.

Auf Lager umgeleitete Superwaffen behalten ihren bestehenden Siedlungspfad. Es sind keine modspezifischen Einheitennamen, Ressourcenleser oder Assets enthalten.
