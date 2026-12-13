---
layout: default
title: "Produktionswarteschlange aufbauen"
lang: de
---

# Produktionswarteschlange aufbauen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Jeder Build liest den Regelschlüssel von Phobos; ein Mod, ein Modus oder eine Karte kann es festlegen. Der Standardwert ist `no`.

```ini
[General]
BuildingProductionQueue=no ; boolean
```

Spieler schalten es mit **Gameplay → Produktionswarteschlange erstellen** in den Optionen (`[VERA] BuildingProductionQueue=yes` in `VERA.INI`) ein. Dieses Feld ist ein Regelwechsel, da die Geländeverformung (`rules/personal_rules.rs`) ist: Der Stamm des nächsten Offline-Szenarios erhält `[General] BuildingProductionQueue=yes`, sodass die Simulation, Speicherungen, Wiedergaben und der Regel-Hash alle denselben Wert lesen und eine Übereinstimmung den ursprünglichen Wert beibehält. Ein Netzwerkraum spielt stattdessen das Kästchen seines Hosts (`HostRules`, [room rules](Networking.md#room-rules)), das der Host auch in den Spieloptionen des Raums ankreuzen kann; das Netzwerkspiel eines Launchers (`tools/spawn`) hat keinen Host und spielt ohne ihn. Der Schlüssel wird außerhalb von `phobos_read` gelesen, sodass die Box den Rest von Phobos nicht einschaltet.

Wenn der Schalter eingeschaltet ist, wird eine BuildingType-Cameo-Presse hinter das laufende oder fertiggestellte Produkt der Kategoriefabrik eingefügt, anstatt gelöscht zu werden oder das gehaltene Gebäude zu ersetzen. Der Bau des in der Warteschlange befindlichen Gebäudes beginnt erst, nachdem das aktuell fertiggestellte Gebäude platziert wurde. Wenn `[VERA] ShiftQueue=` aktiviert ist, kann die bestehende Shift-Click-Stapelwarteschlange von VERA auch mehrere Gebäudekopien anhängen. Ein Computer-Haus, dessen Basisplaner ohne Spielerregeln läuft, behält außerdem einen kleinen Schwanz seiner nächsten geplanten Gebäude, sodass der Schalter sowohl die menschliche Leiste als auch das Bautempo der KI verändert.

Quelle: `HouseClass_BeginProduction` Busy-Ablehnung wird bei `0x4FA520` übersprungen, `FactoryClass_QueueProduction`s Abbruch des zurückgehaltenen Produkts wird bei `0x4C9C7B` übersprungen und `SelectClass::Action`s Busy-Strukturprüfung wird bei `0x6AB689` (`src/Ext/Building/Hooks.cpp`) übersprungen.

## Wo VERA20K es besitzt

- `rules/ruleset.rs` – der gelesene `[General]` und sein Konfigurations-Hash.
- `rules/personal_rules.rs` – das im Szenario-Stammverzeichnis enthaltene Optionsfeld.
- `app/persistence/options_profile.rs` – der `[VERA]` Lese-/Schreibzugriff und die Standardeinstellung.
- `ui/main_menu_dialogs/options.rs` – das Kontrollkästchen „Optionen“ und sein Ereignis.
- `sim/production/factory_lifecycle.rs` – `enqueue_selected` steuert die geschäftige Ablehnung und die Aufgabe des zurückgehaltenen Produkts; das vorhandene generische Warteschlangenende beginnt nach der Platzierung bereits mit dem nächsten Gebäude.
- `sim/snapshot/migration.rs` – die aktuelle Layout-ID und der leere KI-Schwanz, mit dem jede ältere Speicherung konvertiert.
- `sim/ai_base_building.rs` – `HouseAiProduction` behält bis zu vier geplante Gebäudetypen hinter der aktuellen Wahl, und `choose_building` füllt diesen Schwanz nur bei eingeschaltetem Schalter. `advance_building_choice` befördert den nächsten Typ, wenn das aktuelle Gebäude den Hof verlässt; ein aufgegebener Computerbau nimmt denselben Schritt. Die Warteschlange bleibt Teil des Hauszustands, sodass Speicherungen und Hashes sie sehen.
- `sim/production/factory_ai.rs` – ein abgelehnter Computer-Baustart verbraucht den Kopf der Warteschlange, statt den ganzen Schwanz zu löschen; bei ausgeschaltetem Schalter bleibt es das ursprüngliche Löschen.
- `app/input/sidebar_eva.rs` – eine belegte Strukturleiste akzeptiert das Drücken, und eine Schichtwiederholung kann angehängt werden, wenn der Schalter eingeschaltet ist.
- `app/input/dispatch.rs` – übergibt den Regelschalter an die Klickentscheidung.
- `app/presentation/sidebar_build.rs` – öffnet das Abzeichen für die Anzahl der Warteschlangen für Gebäude/Verteidigung, wenn der Laufzeit-Phobos-Schalter oder der Regelschalter eingeschaltet ist. Die Abzeichensuche ist in einem Phobos-Spiel bedingungslos, sodass ein Standardspiel, das nur die Warteschlange einschaltet, dieselbe Strukturfabriksuche liest.
- `sim/production/factory.rs` – `cancel_one` folgt dem `HouseClass_AbandonProduction_RewriteForBuilding @ 0x004FAAD8` von Phobos, der den `BuildCat == DontCare`-Test vom Original ersetzt, sodass ein Strukturabbruch Kopien in der Warteschlange vor dem zurückgehaltenen Produkt entfernt. Das Umschreiben ist in Phobos bedingungslos, und der Regelschalter aktiviert es auch in einem Standardspiel: Der Aufrufer kombiniert `rules.phobos()` mit `[General] BuildingProductionQueue=`. Dadurch wird bei gedrückter Umschalttaste + Rechtsklick auf ABANDON_ALL jede in der Warteschlange befindliche Kopie des angeklickten Typs geleert (wobei auch `Shift-Click Batch Queue` aktiviert ist), anstatt nur das gehaltene Gebäude aufzugeben.

## Grenzen

- Der Computer-Schwanz ist bewusst auf vier geplante Gebäudetypen begrenzt, nicht auf Knotenidentitäten: Ein Typ bleibt erhalten, solange irgendein offener Planknoten ihn noch verlangt; zwei Knoten desselben Typs teilen sich also einen Schwanzplatz. Er erfindet keine neuen Planknoten, überspringt keine Voraussetzungen und erhöht nicht `MaximumQueuedObjects`; ein Knoten, den er nicht platzieren kann, scheitert weiterhin über den normalen Fabrikpfad.
- Gebäudekameen in der Warteschlange verwenden die vorhandene generische Warteschlangenanzahl.
- Ein einzelner Strukturabbruch mit ungleich null BuildCat entfernt eine Kopie aus der Warteschlange und behält das gehaltene Produkt. Der gemeinsame `Abandon_Production`-Rumpf wird über `cancel_production_for_owner` an einem Gebäude in der Warteschlange getestet; die anderen Aufrufer behalten ihre nativen Selektoren (mobile Lieferung und fehlgeschlagene Lieferrückerstattung haben kein BuildCat, und ein Abbruch nach der Platzierung hat kein gehaltenes Produkt und nimmt den Null-Gehalten-Sprung).
- Umschalt-Klick-Batching für Gebäude ist VERAs Komfort und kein natives Verhalten; es wird weiterhin durch `[VERA] ShiftQueue=` und `[General] MaximumQueuedObjects=` geregelt.

## Design-Haltung

Die Gebäudeproduktionswarteschlange stammt aus Phobos, aber VERA20K erhebt sie zu einer First-Party-Player-Option, die in **jedem** Build verfügbar ist – kein Feature-Flag und keine Abhängigkeit von einem Phobos-Regelsatz. Es verändert die Art und Weise, wie die Produktion abläuft, sodass die Simulation als eine Regel des Szenarios erreicht wird, das jeder Peer, jedes Speichern und jede Wiedergabe liest, und nicht als die Präferenz eines Clients. Es verbessert das Spielerlebnis erheblich. Ein Netzwerkraum spielt die Wahl seines Hosts aus, ebenso wie die Geländeverformung des Hosts. Dies folgt dem Präzedenzfall der Shift-Click-Batch-Warteschlange von VERA, die von Ares übernommen und ebenfalls zu einem normalen, immer verfügbaren Komfort entwickelt wurde.
