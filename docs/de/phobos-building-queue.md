---
layout: default
title: "Produktionswarteschlange aufbauen"
lang: de
---

# Produktionswarteschlange aufbauen <a id="building-production-queue"></a>

[English](../phobos-building-queue.md) · [简体中文](../zh-CN/phobos-building-queue.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Jeder Build liest den Regelschlüssel von Phobos; ein Mod, ein Modus oder eine Karte kann es festlegen. Der Standardwert ist `no`.

```ini
[General]
BuildingProductionQueue=no ; boolean
```

Spieler schalten es mit **Gameplay → Produktionswarteschlange erstellen** in den Optionen (`[VERA] BuildingProductionQueue=yes` in `VERA.INI`) ein. Dieses Feld ist ein Regelwechsel, da die Geländeverformung (`rules/personal_rules.rs`) ist: Der Stamm des nächsten Offline-Szenarios erhält `[General] BuildingProductionQueue=yes`, sodass die Simulation, Speicherungen, Wiedergabeen und der Regel-Hash alle denselben Wert lesen und eine Übereinstimmung den ursprünglichen Wert beibehält. Ein Netzwerkraum spielt stattdessen das Kästchen seines Gastgebers (`HostRules`, [room rules](Networking.md#room-rules)), das der Gastgeber auch in den Spieloptionen des Raums ankreuzen kann; Das Netzwerkspiel eines Launchers (`tools/spawn`) hat keinen Host und wird ohne diesen gespielt. Der Schlüssel wird außerhalb von `phobos_read` gelesen, sodass die Box den Rest von Phobos nicht einschaltet.

Wenn der Schalter eingeschaltet ist, wird eine BuildingType-Cameo-Presse hinter das laufende oder fertiggestellte Produkt der Kategoriefabrik eingefügt, anstatt gelöscht zu werden oder das gehaltene Gebäude zu ersetzen. Der Bau des in der Warteschlange befindlichen Gebäudes beginnt erst, nachdem das aktuell fertiggestellte Gebäude platziert wurde. Wenn `[VERA] ShiftQueue=` aktiviert ist, kann die bestehende Shift-Click-Stapelwarteschlange von VERA auch mehrere Gebäudekopien anhängen.

Quelle: `HouseClass_BeginProduction` Busy-Ablehnung wird bei `0x4FA520` übersprungen, `FactoryClass_QueueProduction`s Abbruch des zurückgehaltenen Produkts wird bei `0x4C9C7B` übersprungen und `SelectClass::Action`s Busy-Strukturprüfung wird bei `0x6AB689` (`src/Ext/Building/Hooks.cpp`) übersprungen.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` – der gelesene `[General]` und sein Konfigurations-Hash.
- `rules/personal_rules.rs` – das im Szenario-Stammverzeichnis enthaltene Optionsfeld.
- `app/persistence/options_profile.rs` – der `[VERA]` Lese-/Schreibzugriff und die Standardeinstellung.
- `ui/main_menu_dialogs/options.rs` – das Kontrollkästchen „Optionen“ und sein Ereignis.
- `sim/production/factory_lifecycle.rs` – `enqueue_selected` steuert die geschäftige Ablehnung und die Aufgabe des zurückgehaltenen Produkts; Das vorhandene generische Warteschlangenende beginnt nach der Platzierung bereits mit dem nächsten Gebäude.
- `app/input/sidebar_eva.rs` – ein belegter Strukturstreifen akzeptiert das Drücken, und eine Umschaltwiederholung kann angehängt werden, wenn der Schalter eingeschaltet ist.
- `app/input/dispatch.rs` – übergibt den Regelschalter an die Klickentscheidung.
- `app/presentation/sidebar_build.rs` – öffnet das Abzeichen für die Warteschlangenzählung „Gebäude/Verteidigung“ unter der Funktion „`phobos`“ oder dem Regelschalter.
- `sim/production/factory.rs` – `cancel_one` folgt dem `HouseClass_AbandonProduction_RewriteForBuilding @ 0x004FAAD8` von Phobos, der den `BuildCat == DontCare`-Test von Vanilla ersetzt, sodass ein Strukturabbruch in der Warteschlange befindliche Kopien vor dem zurückgehaltenen Produkt entfernt. Das Umschreiben ist in Phobos bedingungslos und der Regelschalter aktiviert es auch in einem Standard-Build: `cancel_one` folgt entweder der `phobos`-Funktion oder `[General] BuildingProductionQueue=`. Dadurch wird bei gedrückter Umschalttaste + Rechtsklick auf ABANDON_ALL jede in der Warteschlange befindliche Kopie des angeklickten Typs geleert (wobei auch `Shift-Click Batch Queue` aktiviert ist), anstatt nur das gehaltene Gebäude aufzugeben.

## Reste <a id="residuals"></a>

- Der Basisplaner des Computers fordert immer noch ein Gebäude nach dem anderen an; Der Schalter fügt keine neue KI-Planung oder Warteschlangentiefe hinzu.
- In der Warteschlange befindliche Gebäudekameen verwenden die vorhandene generische Warteschlangenanzahl. Die Fabriksuche des Abzeichens löst die Fabrik einer Struktur nur unter Phobos' `StripClass_DrawStrip_FindFactoryDehardCode @ 0x006A9C54` auf, was bedingungslos ist, also öffnet `shows_queue_badge` die Gebäude-/Verteidigungskategorien unter der Funktion `phobos` oder immer dann, wenn der Regelschalter aktiviert ist.
- Die Umschreibung befindet sich im gemeinsamen `House::Abandon_Production`-Körper, aber von den anderen `cancel_production_for_owner`-Aufrufern ändert sich in einem Phobos-Build nur die Trennung des Fabrikgebäudes (`0x0044EE9E..0x0044EEC3`: `all = false` mit dem Index des gehaltenen Typs): Wenn eine in der Warteschlange befindliche Kopie des gehaltenen Typs vorhanden ist, wird diese Kopie nun entfernt und das zurückgehaltene Produkt behalten. Die mobilen Liefer- und `refund_failed_delivery`-Anrufer haben kein BuildCat und haben diesen Arm bereits übernommen, und `abandon_after_placement` läuft, nachdem `complete_placement` das zurückgehaltene Produkt gelöscht hat, so dass Phobos' eigener null-gehaltener Skip Vanilla dort hält. Hier wird nur der Rechtsklickpfad der Seitenleiste durch Tests abgedeckt.
- Die Strukturaufhebungsreihenfolge ergibt sich aus der statischen Dekodierung von `0x004FAAC4..0x004FAB2F`. `factory::tests` führt jetzt die Struktur ABANDON_ALL Drain-then-Abandon-Sequenz (`cancel_all_structures_drain_the_queue_then_the_held_product` und `building_queue_option_drains_copies_in_a_default_build`) aus, sodass sie nicht mehr nur durch Anweisungen unterstützt wird.
- Umschalt-Klick-Batching für Gebäude ist VERAs Komfort und kein natives Verhalten. es bleibt weiterhin durch `[VERA] ShiftQueue=` und `[General] MaximumQueuedObjects=` geregelt.

## Design-Haltung / 设计立场 <a id="design-stance-设计立场"></a>

Die Gebäudeproduktionswarteschlange stammt aus Phobos, aber VERA20K erhebt sie zu einer First-Party-Player-Option, die in **jedem** Build verfügbar ist – kein Feature-Flag und keine Abhängigkeit von einem Phobos-Regelsatz. Es verändert die Art und Weise, wie die Produktion abläuft, sodass die Simulation als eine Regel des Szenarios erreicht wird, das jeder Peer, jedes Speichern und jede Wiedergabe liest, und nicht als die Präferenz eines Kunden. Es verbessert das Spielerlebnis erheblich. Ein Netzwerkraum spielt die Wahl seines Gastgebers aus, ebenso wie die Geländeverformung des Gastgebers. Dies folgt dem Präzedenzfall der Shift-Click-Batch-Warteschlange von VERA, die von Ares übernommen und ebenfalls zu einem normalen, immer verfügbaren Komfort entwickelt wurde.

建筑生产线虽源自 Phobos, 但我们把它转正为所有构建都可用的一方玩家功能: 不依赖 Phobos编译开关, 也不依赖 Phobos 规则集.它会改变生产的玩法,所以以场景规则的形式进入模拟, 所有玩家, 存档和录像读到的都一样, 而不是某个客户端自己的偏好.它能显著改善玩家体验。联机房间使用房主的设置,与地形变形一样.这与 VERA 从 Ares 引入 Shift-Click 批量 队列、并把它转成普通可用功能的先例一致。
