---
layout: default
title: "VERA20k Verhalten und Regel-Engine-Design"
lang: de
---

# VERA20k Verhalten und Regel-Engine-Design <a id="vera20k-behavior-and-rule-engine-design"></a>

[English](../behavior-rule-engine-roadmap.md) · [简体中文](../zh-CN/behavior-rule-engine-roadmap.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


**Englisch** · [简体中文](zh-CN/behavior-rule-engine-roadmap.md)

Dieses Dokument behandelt das Design, die INI-Syntax, die Phobos- und Stock-Trigger-Integration sowie den schrittweisen Implementierungsplan (`Phase 0 – Phase 6`, Schritte `B01–B20`) für die native Verhaltens- und Regel-Engine von VERA20k. Es löst zwei Probleme: Mods können zeitgesteuerte Effekte, Ereignisauslöser, Rekorder und Parameterüberschreibungen über INI-Regeln erstellen und Auslöser-Hosts über einzelne Objekte hinaus auf die Welt, Häuser, Kartenregionen und Objektgruppen erweitern.

Im aktuellen `main` befindet sich der zugehörige Code an zwei Stellen: Phobos `AttachEffect` lebt in [rules/attach_effect.rs](../src/rules/attach_effect.rs) (`1,644` Zeilen), [sim/attach_effect.rs](../src/sim/attach_effect.rs) (`6,087` Zeilen) und [game_entity/attach_effect.rs](../src/sim/game_entity/attach_effect.rs) (`1,095` Zeilen), referenziert durch `59` Dateien in `src/` (`43` Produktionsdateien); Aktien- und Ares-Kartenauslöser leben in [trigger_runtime.rs](../src/sim/trigger_runtime.rs) (`6,508` Zeilen). Regeln und Einschränkungen stammen von [AGENTS.md](../AGENTS.md), [Networking.md](Networking.md), [wasm.md](wasm.md), [capabilities.md](capabilities.md) und [architecture_guards.rs](../src/architecture_guards.rs).

---

## 1. Umfang und Modulaufbau <a id="1-scope-and-module-layout"></a>

### 1.1 Beziehung zu Stock Play, Phobos und Map Triggers <a id="11-relationship-to-stock-play-phobos-and-map-triggers"></a>

1. **In jeden Build kompiliert, durch Daten aktiviert** Der gesamte Engine-Code befindet sich im Standard-Build (einschließlich Release und Wasm) ohne `cfg(feature = "...")` Gating. Beim Laden von Regeln und Karten zeichnet `RuleSet::vera_behaviors()` auf, ob ein `[VeraBehaviors]`-, `[VeraRules]`- oder `Vera.*=`-Schlüssel vorhanden war (nach [phobos_switch.rs](../src/rules/phobos_switch.rs) und [ares_switch.rs](../src/rules/ares_switch.rs)) und berücksichtigt außerdem Regelpakete, die über `MatchSpec` / `RulePolicy` ([Mode Rework Plan](zh-CN/mode-core-plan.md)) aktiviert wurden. Die drei Standardvoreinstellungen (`stock_campaign`, `stock_multiplayer`, `stock_cooperative`) und Einzelhandelskarten ohne diese Tasten lassen den Schalter ausgeschaltet, Simulationsschleifen überspringen die Engine vollständig, der Speicheraufwand ist Null und `state_hash()` ändert sich nicht.
2. **Eine Laufzeit für Einheitenverhalten und Phobos `[AttachEffectTypes]`** Ein Regelgrenzen-Compiler `rules::phobos_ae_compiler` übersetzt Phobos `[AttachEffectTypes]`, Einheit `AttachEffect.*` und Waffen-Gating-Schlüssel in die gleichen internen Definitionen. Sobald bestehende Phobos AE-Tests mit den alten Ergebnissen auf der neuen Engine übereinstimmen, werden die `6,087`-Zeilen-Duplikatlaufzeit in [sim/attach_effect.rs](../src/sim/attach_effect.rs) und das AE `#[cfg(feature = "phobos")]`-Gate entfernt, sodass ein Besitzer im Repo verbleibt.
3. **Bestandskartenauslöser beibehalten, drei Berührungspunkte überbrücken** [trigger_runtime.rs](../src/sim/trigger_runtime.rs) reproduziert viele Macken der `gamemd.exe` (`strtok` Tokenisierung, zerstörte Objekte werden nicht dekrementiert `Tag.refs`, gemeinsame Weiterleitung `TEvent+54`, vorangestellte Ereignislisten). Es bleibt für die Kompatibilität von Einzelhandelskampagnen und Scharmützeln bestehen und teilt nur drei enge Berührungspunkte mit der neuen Engine: gemeinsame Emissionspunkte für Simulationsereignisse, gemeinsame globale/lokale Szenariovariablen und Aktionsaufrufe in den beiden Systemen.

### 1.2 Platzierung der Kistenebene <a id="12-crate-layer-placement"></a>

Die Modulplatzierung folgt [architecture_guards.rs](../src/architecture_guards.rs) (`rules/` darf nicht von `sim/` oder `map/` abhängen; `map/` darf nicht von `sim/`, `render/` oder `app/` abhängen; `sim/` darf nicht von `render/`, `ui/`, `audio/` oder `net/` abhängen):

| Kistenschicht | Modulpfad | Verantwortung |
|---|---|---|
| `vera20k-core::rules` | `rules::behavior_catalog`<br>`rules::vera_behavior_switch`<br>`rules::phobos_ae_compiler` | Liest sieben offene INI-Katalogabschnitte über [ini_value.rs](../src/rules/ini_value.rs) in `BehaviorDef`, `RuleDef`, `EffectDef`, `ConditionDef`, `RecorderDef`, `OperatorDef`, `ButtonDef` und `ParamSlot`; senkt die Phobos AE-Definitionen auf die gleichen Typen; macht schreibgeschützte Kataloge und `vera_behaviors()` auf `RuleSet` verfügbar. |
| `vera20k-core::map` | `map::rule_bindings` | Analysiert `[VeraMapRules]`, `[VeraGroups]` und `[VeraSpatialRegions]` aus Kartendateien, validiert Koordinaten und Referenzen und gibt statische Bindungen aus, ohne `sim/`, `render/` oder `app/` zu berühren. |
| `vera20k-core::sim` | `sim::behavior_engine` (`world.rs`, `bus.rs`, `wheel.rs`, `vars.rs`, `recorder.rs`, `operator.rs`, `slots.rs`, `impulse.rs`, `stat_block.rs`, `bridge.rs`) | Besitzt alle maßgeblichen Zustände: `LiveBehavior`, `LiveRule`, Gruppenaggregationszähler, Fünfbereichszähler `VarStore`, On-Demand `RecorderStore`, `ExclusiveSlotTable` und `ExternalImpulseTrack`; verwaltet abgeleitete (`#[serde(skip)]`) Caches (`ComputedStatBlock`, Ereignisabonnementindex, `TimingWheel`); Gibt schreibgeschützte `PresentationEffect` Einträge für UI, VFX und Audio aus. |
| `sim::command` + `net` | [command.rs](../src/sim/command.rs) und `net` | Fügt den Lockstep-Befehl `VERA_BEHAVIOR_BUTTON_OPCODE` hinzu (zugewiesen bei `>= 0x34`, um zu vermeiden, dass `0x33 TARGET_HOUSE_OPCODE` bereits auf `main` verwendet wird), weitergeleitet über `ControlAuthority` und Raumvereinbarungsprüfungen. |
| `app/` + `ui/` | `app::presentation`<br>[added_parts.rs](../src/ui/added_parts.rs) und `app/input/` | Verbraucht pro Frame `PresentationEffect` Elemente zum Rendern von Tönungen, angehängten Animationen, `Info` Zählern, `ShowCSF` Beschriftungen und `ShowButton` Widgets; kodiert aktive Tastenklicks als Lockstep-Befehle. |

```mermaid
flowchart LR
    subgraph INI["Config Loading (rules/ + map/)"]
        VeraINI["VERA Extension INI ([VeraBehaviors] / [VeraRules] / ...)"]
        PhobosINI["Phobos INI ([AttachEffectTypes] / AttachEffect.*)"]
        Compiler["phobos_ae_compiler + behavior_catalog"]
        MapBind["map::rule_bindings (Map Rules & Spatial Regions)"]
        VeraINI --> Compiler
        PhobosINI --> Compiler
        VeraINI --> MapBind
    end

    subgraph Sim["Simulation Kernel (vera20k-core::sim)"]
        Bus["Event Dispatch + TimingWheel + OccupancyGrid"]
        Store["BehaviorWorld (Behaviors / Rules / VarStore / Recorder)"]
        Pipeline["Operator Evaluation + ExclusiveSlot + ExternalImpulseTrack"]
        Cache["ComputedStatBlock Cache (serde skip)"]
        Bridge["TriggerRuntime Bridge + ScenarioDirector"]
        Compiler --> Store
        MapBind --> Store
        Bus --> Store --> Pipeline --> Cache
        Bridge --> Store
        Store --> Bridge
    end

    subgraph IO["Input & Presentation (sim::command + app/ui)"]
        Lockstep["VERA_BEHAVIOR_BUTTON_OPCODE (>= 0x34) + ControlAuthority"]
        Pres["PresentationEffect (Info / ShowCSF / ShowButton / Paintball / Anim / Audio)"]
        Lockstep --> Bus
        Store --> Pres
    end
```

---

## 2. Kerndesign <a id="2-core-design"></a>

### 2.1 Fünf Hostbereiche (`HostScope`) <a id="21-five-host-scopes-hostscope"></a>

Regeln und Verhaltensweisen können über `HostScope` an jeden von fünf Hosttypen angehängt werden:

* **`World`**: einzelner szenarioweiter Host für verstrichene Zeit, globale Variablen, Timer und Spielergebnisse.
* **`House(HouseId)`**: Host auf Fraktionsebene für Credits, Energiestatus, Technologiestatus und Superwaffen-Events.
* **`Spatial(SpatialRegionId)`**: Kartengeometrie-Host, der einzelne Zellen, horizontale/vertikale Triggerlinien, Zellsätze/Rechtecke und Wegpunktradien unterstützt, verbunden mit [occupancy.rs](../src/sim/occupancy.rs) Bewegung und Brückenzustandsänderungen.
* **`Group(GroupId, AggregatePolicy)`**: fasst mehrere Akteure, Teams oder räumliche Regionen unter einer Regel unter Verwendung von drei Auslöserrichtlinien zusammen (die den Bestand `Tag.repeat = 0 / 1 / 2` abdecken):
  * `AnyOnce`: Wird einmal ausgelöst, wenn ein Mitglied auslöst, trennt dann alle Mitglieder und geht in den Ruhestand.
  * `AllOnce { initial_refs }`: Jedes zufriedene Mitglied trennt die verbleibende Anzahl und verringert sie; Die Regelaktionen werden nur ausgeführt, wenn das letzte aktive Mitglied fertig ist.
  * `EachRepeat`: Wird jedes Mal unabhängig ausgelöst, wenn ein Mitglied auslöst.
* **`Actor(EntityId)`**: Verhalten einer einzelnen Einheit, eines Gebäudes oder einer Projektilhalteeinheit, lokale Zähler und Rekorder.

### 2.2 Aufteilungsregeln (`RuleDef`) und Sustained State (`BehaviorDef`) <a id="22-splitting-rules-ruledef-and-sustained-state-behaviordef"></a>

Triggerlogik und zeitgesteuerte Statuscontainer sind separate Objekte und keine kombinierte Struktur:

* **`RuleDef / LiveRule`**: definiert, wann Ereignisse Aktionen auslösen. Enthält Regel-ID, standardmäßig aktivierten Status, Schwierigkeitsmaske, Wiedergabesmodus (`Once`, `AllGroupOnce`, `Repeat` oder `MaxCount`), `LinkedNext` Verkettung und einen Ereignisausdruck **`EventExpr = Single | AllOf { items, latch_mask } | AnyOf`**. Jedes Unterereignis in `AllOf` kann `latch: bool` festlegen, sodass Ereignisse, die in früheren Frames auftreten, in `LiveRule.completed_bits` aufgezeichnet bleiben, bis die Regel ausgelöst oder zurückgesetzt wird.
* **`BehaviorDef / LiveBehavior`**: zeitgesteuerter Container, der an einen Host angeschlossen ist und alle 13 intrinsischen Verhaltensattribute plus Konfliktschlichtung abdeckt:
  1. **Stapeln** (`Cumulative`): Aktualisierungsdauer bei erneuter Anwendung, Stapeln einzelner Instanzen (bis zu `MaxCount` insgesamt und `PerSourceMaxCount` pro Aufrufer) oder Erhöhen interner Stapelzähler.
  2. **Dauer** (`Duration`): Frame-Countdown oder unbegrenzt während der Verbindung, wenn `HoldDuration=yes`; unterstützt externe Dauerüberschreibungen und Multiplikatoren.
  3. **Timer-Aktualisierung** (`RefreshDuration`): keine, alle Timer zurücksetzen, nur dieselbe Quelle aktualisieren oder verbleibende Frames verlängern.
  4. **Quellenverfolgung** (`SourcePolicy`): `SelfActor`, `Invoker`, `Producer` oder `InheritFromParent`, wobei sowohl die Quell-Entitäts-ID als auch die Quellhaus-ID gespeichert werden.
  5. **Vererbung** (`Inheritable`): Bitflags, die auswählen, ob Verhaltensweisen auf `CreateUnit`, `Transform`, Transport `Entry`/`Exit` oder Typkonvertierung übertragen werden.
  6. **Schild-Umgehung** (`PenetratesIronCurtain` / `PenetratesForceShield`): Steuert, ob der Eiserne Vorhang oder der Force Shield die Befestigung blockiert.
  7. **Trigger-Obergrenze** (`MaxTriggerCount=` / `max_trigger_count: Option<u32>`): läuft ab und wird getrennt, sobald die Trigger-Anzahl die Obergrenze erreicht (`Discarded`).
  8. **Typgruppen** (`Groups`): Gruppen-IDs, die von Bedingungen und `DropBehavior` Entfernungsregeln verwendet werden.
  9. **Tags** (`Mark.Names`): Interne Tag-IDs, die dem Host gewährt werden, während das Verhalten aktiv und online ist, und entfernt werden, wenn es offline oder abgelaufen ist.
  10. **Abklingzeit erneut anwenden** (`ReapplyCooldown`): Blockiert das erneute Anhängen desselben Typs oder derselben Gruppe für N Frames nach dem Entfernen.
  11. **Aktivierungsverzögerung** (`InitialDelay`): Frames, die nach dem Anhängen warten müssen, bevor sie in den aktiven Zustand wechseln und `OnBehaviorStart` auslösen.
  12. **Tick-Intervall** (`Interval`): Frame-Kadenz für regelmäßige Rückrufe, geplant über `TimingWheel`.
  13. **Zähler** (`Counters`): Lokale Ganzzahl-Slots, die mit `LiveBehavior` zugewiesen und bei Ablauf freigegeben werden.
  14. **Exklusiver Slot und Priorität** (`ExclusiveSlot` + `priority`): Löst Konflikte zwischen sich gegenseitig ausschließenden Zuständen wie `Transform`, `OverrideWeapon` und `Teleport`.

Ein `BehaviorDef` kann `child_rules` enthalten, das mit dem Verhalten aktiviert wird, pausiert, wenn es offline geht (z. B. wenn `Powered=yes` die Stromversorgung verliert), und bereinigt, wenn es abläuft. Regeln auf Kartenebene hängen direkt an `World`, `House`, `Spatial` oder `Group` an, ohne versteckte Dummy-Einheiten zu erzeugen.

### 2.3 `EventContext` und Triggerkatalog <a id="23-eventcontext-and-trigger-catalog"></a>

Jeder Trigger übergibt eine unveränderliche Wertestruktur `EventContext`:

```text
EventContext
 ├── event_kind: EventKind                        (trigger type ID)
 ├── host: HostScope                              (attached rule host)
 ├── actor: Option<EntityId>                      (primary subject: damaged unit, firer, mover)
 ├── target_or_other: Option<TargetRef>           (interactive object: Entity / Cell / Coord)
 ├── source: Option<EntityId>                     (attacker / producer / behavior invoker)
 ├── source_house: Option<HouseId>                (source or latched entering house)
 ├── projectile: Option<EntityId>                 (associated projectile)
 ├── location: Option<(i16, i16, MovementLayer)>  (cell coordinate and ground/bridge/air layer)
 └── payload: EventPayload                        (typed per-event values)
```

Für plattformübergreifenden Determinismus und Null-Heap-Zuweisungen in Hot-Loops verwenden Simulationsmengen **`SimFixed` (`I16F16`, [fixed_math.rs](../src/util/fixed_math.rs)) oder Ganzzahlen**, nullfähige Ganzzahlen verwenden `Option<u16>` / `Option<i32>`, Ziele, die keine Einheiten sein dürfen, verwenden `TargetRef::Entity | Cell | Coord` und Zeichenfolgenbezeichner werden als `InternedId` ([intern.rs](../src/sim/intern.rs)) interniert.

#### A. Schauspieler und allgemeine Auslöser (39 Einträge) <a id="a-actor-and-general-triggers-39-entries"></a>

Um zu vermeiden, dass in jedem Frame 20.000 Entitäten gescannt werden, abonnieren zustandsbasierte Bedingungen Mutationen beim besitzenden Setter, anstatt jeden Tick abzufragen:

| Auslöser | Host-Bereich | Nutzlast | Versandpfad | Notizen |
|---|---|---|---|---|
| `OnTakeDamage` | `Actor` | `source: Option<EntityId>`, `damage: SimFixed`, `source_total: SimFixed`, `all_total: SimFixed` | Push-on-Schaden anwenden | Historische Gesamtwerte umfassen den aktuellen Treffer; Verlaufsspeicher wird nur zugewiesen, wenn er abonniert ist |
| `OnHitBy` | `Actor` | `warhead: InternedId`, `final_damage: SimFixed` | Auf Trefferauflösung drücken | Feuert nach Angreifer `OnHitTarget`; wird übersprungen, wenn `ImmuneTo` oder die Panzerung dazu führt, dass die Einheit den Sprengkopf ignoriert |
| `OnAttackedBy` | `Actor` | `attacker: EntityId`, `weapon_slot: Option<u16>`, `projectile: Option<EntityId>` | Waffenfeuer vorantreiben | Erkennt den Schuss des Angreifers; kann nach Waffenslot-Index filtern |
| `OnTimer` | Irgendein | `last_trigger_frame: u64` | `TimingWheel` | Löst alle N Spielframes aus |
| `OnAimed` | `Actor` | `target: Option<TargetRef>` | Push on target write | Das Ziel kann eine Entität, eine Zelle oder eine Koordinate sein
| `OnProjectileComing` | `Actor` | `projectile: EntityId`, `launcher: Option<EntityId>` | Auf Projektil-Spawn drücken | Nur für Projektile, die auf dieses Unternehmen zielen |
| `OnBirth` | `Actor` | `producer: Option<EntityId>`, `source_behavior: Option<BehaviorDefId>`, `build_frames: Option<i32>` | Push auf Spawn/Lieferung | Intrinsisches Spawn-Verhalten kann die Quelle auf sich selbst oder den Produzenten festlegen; Fabrikeinheiten haben kein Quellverhalten |
| `OnKilled` | `Actor` | `killer: Option<EntityId>`, `killing_warhead: Option<InternedId>` | Vor dem Ablassen drücken | `killer` kann `None` sein (Selbstzerstörung, Umwelt) |
| `OnFire` | `Actor` | `target: Option<TargetRef>`, `weapon_slot: Option<u16>`, `projectile: Option<EntityId>` | Waffenfeuer vorantreiben | Kann an der Waffe oder an der Einheit angebracht werden, gefiltert nach Waffenindex |
| `OnSpawnFire` | `Actor` | `spawnee: Option<EntityId>`, `target: Option<TargetRef>`, `weapon_slot: Option<u16>`, `projectile: Option<EntityId>` | Drücken Sie auf Spawnee-Feuer | Benachrichtigt den Träger über `SpawnerId`, wenn ein erzeugtes Flugzeug/eine Rakete abgefeuert wird |
| `OnMission` | `Actor` | `mission: Option<i32>`, `target: Option<TargetRef>` | Missionsänderung vorantreiben | Brände beim Übergang; optionales Intervall über `TimingWheel` wenn Retriggerung konfiguriert ist |
| `OnEntry` | `Actor` | `carrier: EntityId`, `passengers: SmallVec<[EntityId; 8]>`, `used_space: i32`, `native_passenger_cap: bool`, `is_garrison: bool` | An Bord/Garnison schieben | Deckt sowohl Fahrzeugtransporte als auch Garnisonsgebäude ab |
| `OnExit` | `Actor` | `carrier: EntityId`, `remaining_passengers: SmallVec<[EntityId; 8]>`, `used_space: i32`, `native_passenger_cap: bool`, `is_garrison: bool` | Drücken Sie auf Entladen/Evakuieren | Liefert verbleibende Passagierliste und -volumen |
| `OnEntryBy` | `Actor` | `passenger: EntityId`, `passengers: SmallVec<[EntityId; 8]>`, `used_space: i32`, `native_passenger_cap: bool`, `is_garrison: bool` | An Bord/Garnison schieben | Trägerseitiges Gegenstück zu `OnEntry` |
| `OnExitBy` | `Actor` | `passenger: EntityId`, `remaining_passengers: SmallVec<[EntityId; 8]>`, `used_space: i32`, `native_passenger_cap: bool`, `is_garrison: bool` | Drücken Sie auf Entladen/Evakuieren | Trägerseitiges Gegenstück zu `OnExit` |
| `OnBehaviorStart` | Behälter | `behavior: BehaviorDefId` | Push-on-Aktivierung | Wird ausgelöst, sobald `InitialDelay` beendet ist; Ketten in `Interval` oder `Next` Effekte |
| `OnBehavior` | Behälter | `behavior: BehaviorDefId` | `TimingWheel` | Läuft alle `Interval` Frames, solange es aktiv ist; warnen Autoren vor winzigen Abständen bei großen Armeen |
| `OnBehaviorExpire` | Behälter | `behavior: BehaviorDefId`, `reason: ExpireReason` | Push on Teardown | Unterscheidet `NaturalExpire`, `Removed`, `HostDeath` und `Discarded` |
| `OnBehaviorStack` | `Actor` | `behavior: BehaviorDefId`, `stack_count: i32` | Push auf Stapelwechsel | Wird nur aktiviert, wenn Schichten von `behavior` hinzugefügt oder entfernt werden |
| `OnHitTarget` | `Actor` | `target: TargetRef`, `damage: SimFixed`, `projectile: Option<EntityId>` | Auf Trefferauflösung drücken | Feuert vor dem Ziel `OnHitBy` |
| `OnFatalDamage` | `Actor` | `attacker: Option<EntityId>`, `damage: SimFixed` | Push before letal check | Feuert vor `PreventDeath` Klemmung |
| `OnTransportSpace` | `Actor` | `used_space: i32`, `total_space: i32` | Ladungswechsel anschieben | Wird nur überprüft, wenn sich der Transportinhalt ändert |
| `OnLandType` | `Actor` | `land_type: InternedId` | Drücken Sie auf Zellen-/Landwechsel | Wird überprüft, wenn eine neue Zelle eingegeben wird oder wenn das zugrunde liegende `LandType` mutiert |
| `OnCrush` | `Actor` | `crusher: EntityId` | Push-on-Crush-Ereignis | Direkt durch Crush Resolution abgefeuert |
| `OnHealthCondition` | `Actor` | `hp: i32`, `max_hp: i32`, `ratio: SimFixed` | Drücken Sie auf HP-Änderung | Unterstützt flache HP- und Prozentschwellenwerte mit optionalem Edge-Triggering |
| `HoldDuration=yes` | Irgendein | Keine | Passiv (null Ticks) | Hält passive Modifikatoren auf unbestimmte Zeit am Leben, ohne die Regeln in jedem Frame aufzuwecken |
| `OnHouseTransfer` | `Actor` | `new_house: HouseId`, `is_mind_control: bool` | Vor dem Schreiben durch den Eigentümer drücken | Wird ausgelöst, bevor der Hauszeiger der Entität aktualisiert wird, damit die Regeln den alten Eigentümer sehen |
| `OnAmmoCount` | `Actor` | `ammo: i32`, `max_ammo: i32` | Auf Munitionswechsel drücken | Abgefeuert bei Schussverbrauch und Nachladen |
| `OnCounterCondition` | Irgendein | Boolesche `And`/`Or`/`Not` Prädikate mit Quellfilter | Drücken Sie auf Zähler schreiben | Wird ausgewertet, wenn sich übereinstimmende Zähler ändern |
| `OnPlayerMoney` | `House` / `Actor` | `house: HouseId`, `credits: i64` | Forcieren Sie die Änderung des Wirtschaftsbuchs | Abonniert Haus `Credits` Änderungen ([economy.rs](../src/sim/economy.rs)) |
| `OnPlayerPower` | `House` / `Actor` | `house: HouseId`, `power_output: i32`, `power_drain: i32`, `ratio: SimFixed` | Drücken Sie auf Power Recalc | Wird nur ausgewertet, wenn sich die Stromproduktion oder der Stromverbrauch im Haus ändert |
| `OnPassengerCount` | `Actor` | `count: i32` | Ladungswechsel anschieben | Wird ausgewertet, wenn sich die Länge des Passagiervektors ändert |
| `OnStartMoving` | `Actor` | Aufgeteilt in `OnMoveStart`, `OnMoveStop` und `OnMovingInterval` | Übergangsschub + Bewegungsintervall | Bei inaktiven Einheiten fallen keine Kontrollen an |
| `OnStorage` | `Actor` | `stored_ore: i32`, `capacity: i32` | Erzlagerwechsel vorantreiben | Wird beim Ernten, Entladen oder Entladen abgefeuert |
| `WarheadDetonate` | `Spatial` / `Actor` | `launcher: Option<EntityId>`, `hit_target: Option<TargetRef>`, `cell: (i16, i16, MovementLayer)` | Sprengkopf-Detonationshaken | Das Verhalten des Sprengkopfes wurde behoben: Verhalten beim Anbringen/Entfernen von `Mark`, Detonationseffekte ausführen |
| `Compare` | Zwei Themen | `lhs_val: SimFixed`, `rhs_val: SimFixed` | Begrenztes Intervall / Push-Änderung | Vergleicht Distanz, HP-Delta, Munitionssumme usw. Erfordert eine Prüfintervallobergrenze oder ein explizites Partner-Handle; keine vollständigen N-Quadrat-Schleifen |
| `OnSelect` | `Actor` | `selecting_house: HouseId` | Nur lokale Präsentation | Die Auswahl erfolgt clientlokal; Der Regellader lehnt alle an `OnSelect` | gebundenen `SimEffect` ab
| `OnButtonClick` | `Actor` / `House` | `button_id: ButtonDefId`, `target: Option<TargetRef>`, `sender_house: HouseId` | Lockstep-Befehl | Sendet einen von `ControlAuthority` geprüften Netzwerkbefehl und führt ihn für alle Peers im gleichen Simulationsrahmen aus |
| `RecorderCondition` | Irgendein | `var_key: VarKey`, numerisch oder `TypeId`/`TypeList` prüfen | Drücken Sie auf variable Spülung | Entspricht internierten `TypeId`- oder `Mark`-Sätzen und nicht Teilzeichenfolgen-Scans |

#### B. Nicht-Schauspieler-Veranstaltungen (4 Bereiche) <a id="b-non-actor-host-events-4-domains"></a>

| Host-Bereich | Veranstaltungen | Nutzlast und Trigger-Site |
|---|---|---|
| `Spatial` | `OnCellEnter`, `OnCrossLine`, `OnZoneEnter`, `OnBridgeCollapsed`, `OnTerrainMutated` | Wird abgefeuert, wenn übereinstimmende Einheiten Zellen/Linien/Regionen betreten (`actor`, `house`, `cell`, `layer`) oder wenn Krater/Brückenschäden Zellen wechseln ([terrain_deformation.rs](../src/sim/world/terrain_deformation.rs)) |
| `House` | `OnHouseBuilt`, `OnHouseLostAll`, `OnHouseSuperWeaponFired`, `OnHouseSuperWeaponReady`, `OnHouseDiscovered`, `OnHouseDiplomacyChanged` | Wird abgefeuert, wenn die Einheit/das Gebäude fertiggestellt ist, alle Einheiten/Gebäude/die Marine verloren gegangen sind, die Superwaffe bereit/abgefeuert ist, das erste Leichentuch entdeckt wurde und sich die Allianz geändert hat |
| `World` | `OnMatchStart`, `OnScenarioTime`, `OnGlobalTimerExpired`, `OnVarChanged`, `OnAmbientLight`, `OnCratePicked`, `OnTypeCountChanged` | Wird beim Start des Szenarios abgefeuert, verstrichene Sekunden, globaler Timer Null, Variablenaktualisierungen, Beleuchtungsschwellenwerte, Kistenabholungen und Überschreitungen der Live-Einheitstyp-Zählung |
| `Group` | `OnGroupAny`, `OnGroupAll`, `OnGroupMemberChanged` | Wird ausgelöst, wenn eine Gruppe `AnyOnce` / `AllOnce` auflöst oder wenn Mitglieder beitreten/verlassen |

### 2.4 Effekte und anhaltende Zustände <a id="24-effects-and-sustained-states"></a>

#### A. Sofortige Effekte (24 Einheiteneffekte + Szenariosteuerung) <a id="a-instant-effects-24-unit-effects-scenario-control"></a>

| Gruppe | Effektnamen | Verhalten und Einschränkungen |
|---|---|---|
| Verhaltenskontrolle | `AddBehavior` (`AddEffect`), `DropBehavior` (`DropEffect`) | Fügt Verhaltensweisen nach ID, Gruppe oder `Mark` auf Host, Quelle, interaktivem Objekt oder Zelle hinzu oder entfernt sie; unterstützt verkettete Effekte |
| Waffen und Superwaffen | `LaunchWeapon`, `LaunchSuperWeapon` | `LaunchWeapon` feuert eine benannte Waffe oder eine Slot-Waffe zwischen einer beliebigen Quelle und einem Ziel/einer Zelle ab; `LaunchSuperWeapon` feuert über den vorhandenen Superwaffenbesitzer |
| Visuell und Lebenszyklus | `SpawnAnimation`, `Remove`, `Suicide` | Erzeugt eine Animation in einer Zielzelle/einem Zielversatz; `Remove` verschwindet lautlos; `Suicide` durchläuft die normale `OnKilled` und End-of-Tick-Bereinigung |
| Gesundheit, Spawn, Credits | `ModifyHealth`, `CreateUnit`, `CounterModifier`, `GetEXP`, `GetMoney` | `ModifyHealth` wendet festen Schaden/Heilung, Prozentsatz oder festgelegte HP an; `CreateUnit` ehrt `Inheritable` für Verhaltensweisen und Regeln; `GetMoney` ändert Haus `Credits` ([economy.rs](../src/sim/economy.rs)); `CounterModifier` schreibt `VarStore` und pusht Änderungen |
| Bewegung & Befehle | `ForceMoveTo`, `CommandMoveTo`, `ClearDisguise`, `ClearTarget`, `Mission` | `ForceMoveTo` verlagert sich nach Passierbarkeits-/Belegungsprüfungen in eine feste oder zufällige Zelle/Koordinaten; `CommandMoveTo` gibt eine bahnbrechende Bewegungsmission heraus; `ClearDisguise`, `ClearTarget` und `Mission` rufen den Einheitenauftragseigentümer | auf
| Flächenscan | `SearchArea` | Scannt Zellen, Einheiten oder Projektile innerhalb des Radius/der Form und wendet untergeordnete Effekte an. Muss [occupancy.rs](../src/sim/occupancy.rs) räumliche Buckets abfragen, anstatt alle Entitäten zu scannen |
| Eigentum & Fracht | `TechModifier`, `TransferOwnership`, `ClearMindControl`, `AmmoModifier`, `PassengerModifier` | `TechModifier` passt die Hausvoraussetzungen an; `TransferOwnership` verwaltet explizit die Verhaltenseigentümerschaft über `KeepInvoker`, `RetargetNewOwner` oder `TransferOnlyIfMarked`; `ClearMindControl` stellt das ursprüngliche Haus wieder her; `AmmoModifier` und `PassengerModifier` aktualisieren Munition/Fracht und senden Ereignisse aus |
| Audio | `PlayAudio` | Hängt einen Soundhinweis an `PresentationEffect` an, ohne `world_hash` zu ändern |
| Szenario & Brücke | `EnableRule`, `DisableRule`, `ForceRule`, `AttachToGroup`, `DetachFromGroup`, `DestroyGroup`, `SetVar`, `ControlTimer`, `SetDiplomacy`, `SpawnTeam`, `EndMatch`, `BridgeLegacyTrigger` | Steuert benannte Regeln und Gruppen, Variablen, Szenario-Timer, Hausallianzen, Team-Spawns, Spielergebnisse und Aufrufe ins Lager [trigger_runtime.rs](../src/sim/trigger_runtime.rs) |

#### B. Unterstützte Staaten (21 Staaten + `Mark`) <a id="b-sustained-states-21-states-mark"></a>

| Kategorie | Anhaltender Zustand | Umsetzung und Konfliktbearbeitung |
|---|---|---|
| Statistik- und Kampfmodifikatoren | `Status`, `DamageModifier`, `ImmuneTo`, `Silence`, `DisableThreatSearch`, `SearchOnAllies` | Kampf, Bewegung und Zielen lesen diese Werte bei jeder Einheit, daher würden Listen des Laufverhaltens pro Frame 20.000 Schlachten beeinträchtigen. Stattdessen speichert jede Entität einen kompakten **`ComputedStatBlock`** Cache, der nur dann neu erstellt wird, wenn Verhaltensweisen angehängt, gelöst oder in den Online-/Antriebszustand umgeschaltet werden: Feuerkraft/Panzerung/Geschwindigkeit/ROF/Reichweitenmultiplikatoren, zusätzliche Reichweite, Krit-Modifikatoren, Tarnbarkeit, `Silence`, `DisableThreatSearch`, `SearchOnAllies`, Sprengkopf-/Kategorie-Immunitäten und `DamageModifier` flache Regeln zum Hinzufügen/Klemmen/Überschreiben. |
| Überlebens- und Eingabesperren | `PreventDeath`, `NoSelect`, `NoCommand`, `NoLegalTarget`, `PowerOff` | `PreventDeath` klemmt HP nach `OnFatalDamage` auf mindestens `1`; `NoSelect` und `NoCommand` Gate sowohl Client-Eingabe als auch `ControlAuthority` Validierung; `NoLegalTarget` versteckt sich vor Zielscans; `PowerOff` zwingt das Eigentümerhaus zu niedrigem Stromverbrauch. |
| Standeinheiten | `Stand` | Erzeugt ein verknüpftes `EntityId` (`is_stand = true`), synchronisiert den relativen Versatz und die Ausrichtung jedes Frames, unterstützt unabhängiges Zielen/Schaden und verschwindet, wenn das Verhalten endet oder der Master stirbt. |
| Sich gegenseitig ausschließende Staaten | `Transform`, `OverrideWeapon`, `Teleport` | Mehrere Morphs, Waffenüberschreibungen oder Teleports können nicht gleichzeitig aktiv sein. Sie werden in **`ExclusiveSlotTable`** sortiert nach `(priority, attach_seq)` registriert: Nur der oberste Eintrag wird wirksam, und wenn er entfernt oder abläuft, wird automatisch der nächste Stapeleintrag oder der Basistyp/die Basiswaffe der Einheit wiederhergestellt. `Transform` überträgt Verhaltensweisen/Zähler gemäß `Inheritable`. |
| 3D-Physikimpuls | `Force` | Schreibt Rohkoordinaten niemals direkt. Kontrollierte Einheiten weisen bei Bedarf einen Festpunkt zu **`ExternalImpulseTrack`** (`vel_xyz`, `accel_xyz`, `gravity` in `SimFixed`). Mehrere `Force`-Verhalten addieren Vektoren, integrieren einmal pro Frame vor der Bewegung und fragen [resolved_terrain.rs](../src/map/resolved_terrain.rs), [cell_map.rs](../src/sim/cell_map.rs) und [occupancy.rs](../src/sim/occupancy.rs) nach Bodenhöhe und gültigen Landezellen ab. |
| Präsentation und Benutzeroberfläche | `Paintball`, `AttachAnimation`, `Info`, `ShowCSF`, `ShowButton` | Nur als leichte Griffe in `LiveBehavior` gelagert; Jeder Frame gibt schreibgeschützte `PresentationEffect` Elemente aus: `Paintball` steuert die Tönung der Einheit, `AttachAnimation` verfolgt Animationen, `Info` und `ShowCSF` füttern schwebende Anzeigen oder [added_parts.rs](../src/ui/added_parts.rs) UI-Widgets und `ShowButton` macht anklickbare Aktionsschaltflächen verfügbar. |
| Schlagworte | `Mark` | Behält referenzgezählte `InternedId`-Tags auf dem Host für `ConditionDef` und Sprengkopfentfernungsfilter bei. |

### 2.5 Variablen, Rekorder (`Recorder`) und Operatoren (`Operator`) <a id="25-variables-recorders-recorder-and-operators-operator"></a>

* **Variablenspeicher mit fünf Gültigkeitsbereichen (`VarScope`)**: adressiert durch `Campaign` (Indizes `0..50` Alias-Aktienszenario-Globals), `Match` (Indizes `0..100` Alias-Aktien-Locals), `House`, `Group` oder `Actor`. Werte (`VarValue`) sind streng typisiert: `Fixed(SimFixed)`, `Int(i64)`, `Bool(bool)`, `Entity(Option<EntityId>)`, `TypeId(InternedId)`, `TypeList(SmallVec<[InternedId; 8]>)` oder `EntityList(SmallVec<[EntityId; 8]>)`, mit festen Größenobergrenzen (z. B. `32` Elemente) und ohne Heap-zugewiesene beliebige Zeichenfolgen.
* **Bei Bedarf `Recorder`**: Inaktive Einheiten weisen keine Verlaufspuffer zu. Nur wenn eine Entität ein `Recorder` trägt oder historische `OnTakeDamage`-Gesamtwerte abonniert, weist `RecorderStore` ein `EntityRecorderSlot` zu. Schadenskarten pro Quelle verwenden begrenzte `BTreeMap<EntityId, SimFixed>` (begrenzt auf `64` Quellen mit deterministischer Räumung). `FlushMode` unterstützt `OnExpire` (liest den Standardwert, bis er geleert wird), `Periodic(frames)` und `Immediate` und überträgt Aktualisierungen beim Schreiben an `RecorderCondition` Abonnenten.
* **Typisierte `Operator`-Pipeline**: Das Ändern von INI-Textzeilen zur Laufzeit ist bei Multiplayer-Clients langsam und brüchig. Stattdessen binden sich Operatoren beim Laden an eine stark typisierte Enumeration **`ParamSlot`** (z. B. `EffectParam::CreateUnitTypes`, `EffectParam::ModifyHealthAmount`, `EffectParam::LaunchWeaponRange`, `BehaviorParam::Duration`) mit zwei Richtungen: **`Inbound`** (ändert Effekte, die kurz vor der Landung auf dem Host stehen) und **`Outbound`** (ändert die vom Host ausgegebenen Effekte). Aktive Operatoren sortieren deterministisch nach `(priority, attach_seq)` und falten `Override | Add | Sub | Mul | ClampMin | ClampMax | AppendList`.

### 2.6 Einschränkungen (`ConditionDef`) und Speicherbudget <a id="26-constraints-conditiondef-and-memory-budget"></a>

#### A. Integrierte Einschränkungen (`ConditionDef`) <a id="a-built-in-constraints-conditiondef"></a>

Bedingungen werden zum Zeitpunkt des Ladens in einen booleschen Bytecode mit flachem Kurzschluss kompiliert, der anhand von Entitätsfeldern und `ComputedStatBlock` ausgewertet wird:

1. Aktuelle Zelle `LandType` ([resolved_terrain.rs](../src/map/resolved_terrain.rs))
2. Techno-Kategorie (`Infantry`, `Vehicle`, `Building`, `Aircraft` 4-Bit-Maske)
3. Räumliche Lage- und Bewegungsebene (Luft, Boden, Wasser, `MovementLayer`)
4. Hausbeziehung (`Owner`, `Allies`, `Enemies`, `Neutral`)
5. Hausstromstatus (grün, gelb, rot)
6. Haus `Credits` Betragsvergleich
7. Ziel hält Verhalten (optionale minimale/maximale Stapelanzahl)
8. Das Ziel hält das Verhalten nicht fest
9. Das Ziel enthält das Tag `Mark`
10. Das Ziel enthält kein `Mark`-Tag
11. Das Ziel entspricht der ID-Whitelist
12. Das Ziel stimmt nicht mit der ID-Blacklist überein
13. Ziel ist ein Projektil
14. Das Ziel entspricht dem Projektiltyp oder der Führungsklasse
15. Zielobjekt gehört zu einem Zivil-/Passivhaus
16. Ziel ist eine `Stand` Entität (`is_stand`)
17. Zielpanzerungstyp
18. Ziel-HP-Menge oder -Prozentsatz
19. Entfernung zum interaktiven Ziel innerhalb der Reichweite (verglichen mit der quadrierten Entfernung von `SimFixed`)
20. Verhaltensquelle entspricht Anforderung (`Self`, `Invoker`, `OwnerHouse`, `SameSource`)
21. Zusätzliche Prüfungen: unter dem Eisernen Vorhang / Force Shield, im Limbo / Aufbau, `VarStore` Prädikat

#### B. Speicherbudget bei 20.000 Einheiten <a id="b-memory-budget-at-20000-units"></a>

| Szenario | Speicherstrategie | Spitzenspeicher |
|---|---|---|
| Einzelhandelsspiel ohne VERA-Verhaltensschlüssel | Leerer Header; alle Speicherlänge Null | **`0 B`** |
| 20.000 Einheiten mit 2.000 aktiven AE-Trägern (durchschnittlich 3 Stapel) | Entitäten fügen nur einen `Option<NonZeroU32>` Slot-Index (`4 B`) hinzu; Aktive Träger verteilen `ComputedStatBlock` (~64 B) und verpackte `LiveBehavior` (~56 B) | **`< 4 MiB`** |
| Alle 20.000 Einheiten tragen 4 aktive Stapel + 2.000 `Recorder` Träger | Flache zusammenhängende `SlotVec` Speicherung, keine Heap-Strings, On-Demand `RecorderStore` und `ExclusiveSlotTable` | **`< 24 MiB`** |

---

## 3. Frame-Ausführung, Multiplayer-Synchronisierung und Snapshots <a id="3-frame-execution-multiplayer-sync-and-snapshots"></a>

### 3.1 Platzierung in `master_frame.rs <a id="31-placement-in-master_framers"></a>

Der Motor wird in einer festen Befehl an [`master_frame.rs`](../src/sim/world/master_frame.rs) angeschlossen, ohne die relative Befehl des Lagerbestands `LOGIC_STEPS` zu ändern:

```mermaid
flowchart TD
    S0["1. Command Ingress & Admission (Decode VERA_BEHAVIOR_BUTTON_OPCODE -> ControlAuthority check -> OnButtonClick)"]
    S1["2. Triggers (Run stock TriggerRuntime -> sync shared Global/Local variables via bridge)"]
    S2["3. BehaviorRulesTick (Only when vera_behaviors is active: step TimingWheel -> expire & OnBehaviorExpire -> non-actor rules -> rebuild dirty ComputedStatBlock)"]
    S3["4. LogicVector & Combat (Unit AI / move / fire / damage / cargo / capture push events; ExternalImpulseTrack integrates Force velocity before move)"]
    S4["5. Factories & Houses (Delivery emits OnBirth; Economy & power recalc emit OnPlayerMoney / OnPlayerPower)"]
    S5["6. FrameCommit & PendingDelete (Reap Dying hosts' remaining behaviors & recorders -> export PresentationEffect -> compute state_hash)"]

    S0 --> S1 --> S2 --> S3 --> S4 --> S5
```

### 3.2 Befehl bei Kampfschadenereignissen <a id="32-combat-damage-event-order"></a>

1. Waffenfeuer gibt `OnFire` / `OnSpawnFire` ab; Ziel erhält `OnAttackedBy`; Zielprojektile emittieren beim Spawnen `OnProjectileComing`.
2. Die Auswirkungsauflösung gibt den Angreifer `OnHitTarget` aus und bewertet dann die Operatoren `Outbound` und `Inbound` auf Schaden und angehängte Verhaltensüberschreibungen.
3. Zielprüfungen `ImmuneTo`: Wenn immun oder ignoriert, überspringen Sie `OnHitBy`; Andernfalls wird `OnHitBy(warhead, final_damage)` ausgegeben.
4. Wende Rüstung, `ComputedStatBlock` und `DamageModifier` Multiplikatoren/Klammern an; HP abziehen und `OnHealthCondition` und `OnTakeDamage` ausgeben (Aufzeichnungsverlauf, wenn abonniert).
5. Wenn HP auf Null fällt, wird `OnFatalDamage` ausgegeben; Wenn `PreventDeath` vorhanden ist, klemmen Sie HP auf mindestens `1`.
6. Wenn es schwerwiegend ist, geben Sie `OnKilled` und `OnBehaviorExpire(HostDeath)` aus, verarbeiten Sie `Inheritable` Übertragungen und überlassen Sie die Bereinigung dem Abfluss am Ende des Ticks `PendingDelete`.

### 3.3 `OnSelect` und `OnButtonClick` im Mehrspielermodus <a id="33-onselect-and-onbuttonclick-in-multiplayer"></a>

* **`OnSelect` bleibt ausschließlich lokal**: Die Einheitenauswahl gehört zum lokalen Client-Ansichtsstatus von `LocalViewIdentity`, bleibt von `fold_identity()` und `state_hash()` ausgeschlossen und wird niemals über das Netzwerk gesendet. An `OnSelect` gebundene Regeln werden beim Laden überprüft, um nur `PresentationEffect` Einträge zuzulassen (Texthinweise, lokale Sounds, UI-Hervorhebungen); Durch das Binden eines simulationsmutierenden `SimEffect` schlägt die Validierung sofort fehl.
* **`OnButtonClick` durchläuft Lockstep-Befehle**:
  1. `ShowButton` lebt auf `LiveBehavior` innerhalb des Simulationsstatus und teilt der Benutzeroberfläche mit, welche aktiven Schaltflächen, Symbole und Abklingzeitüberlagerungen gezeichnet werden sollen.
  2. Durch Klicken auf eine Schaltfläche wird ein neuer Lockstep-Befehl **`VERA_BEHAVIOR_BUTTON_OPCODE`** (zugewiesen an **`>= 0x34`**, frei von `0x33 TARGET_HOUSE_OPCODE` auf `main`) gesendet, der das Host-Handle, die Schaltflächen-ID und die Zielreferenz codiert.
  3. Beim Tick der Zielsimulation dekodiert jeder Client den Datensatz, leitet ihn durch `ControlAuthority` ([world_commands.rs](../src/sim/world/world_commands.rs), wobei auch `NoCommand` berücksichtigt wird), wobei jede Schaltfläche im umfassenden `CommandCapability`-Match explizit `UnitsOnly` (taktische Fähigkeiten der Einheit) oder `FullControl` (Haus-/Wirtschaftsfähigkeiten) zugeordnet wird, anstatt in `_ => false` zu fallen, Credits/Abklingzeiten/Bedingungen validiert und `OnButtonClick` deterministisch versendet.
  4. Der neue Opcode und das Feature-Flag werden in `MultiplayerAgreement` und [Networking.md](Networking.md) registriert, sodass ältere Clients eine eindeutige lokalisierte Ablehnungsmeldung erhalten, anstatt stillschweigend zu desynchronisieren.

### 3.4 Rekursionsgrenzen und Snapshot-Layout <a id="34-recursion-limits-and-snapshot-layout"></a>

* **Rekursion und Instanzbegrenzungen**: Nach `MAX_TRIGGER_SPRING_DEPTH` in [trigger_runtime.rs](../src/sim/trigger_runtime.rs) verhindern vier feste Grenzen Endlosschleifen und außer Kontrolle geratenen Speicher: `MAX_DISPATCH_DEPTH = 16`, `MAX_EFFECTS_PER_DISPATCH = 1024`, `MAX_BEHAVIORS_PER_ENTITY = 64` und ein Wiedereintrittsflag pro Regel `dispatch_guard`. Das Erreichen einer Obergrenze stoppt die weitere Expansion am exakt gleichen deterministischen Punkt auf allen Clients und protokolliert eine Warnung.
* **Positionale binäre Snapshots**: folgt `save_codec` und `traced_snapshot_layout()` in [snapshot.rs](../src/sim/snapshot.rs):
  * Alle maßgeblichen Zustände (`LiveBehavior`, `LiveRule`, Gruppenzähler, `VarStore`, `RecorderStore`, Abklingkarten, `ExclusiveSlotTable`, `ExternalImpulseTrack`, `next_seq`) werden serialisiert und in [world_hash.rs](../src/sim/world/world_hash.rs) zusammengefasst, ohne `#[serde(flatten)]` oder `#[serde(skip_serializing_if)]`.
  * Abgeleitete Caches (`EventSubscriptionIndex`, `TimingWheel`, `ComputedStatBlock`) enthalten `#[serde(skip)]` und werden beim Laden deterministisch neu erstellt, überprüft in Debug-Builds über `debug_assert!`.

---

## 4. INI-Konfigurationssyntax und Beispiele <a id="4-ini-configuration-syntax-and-examples"></a>

### 4.1 Abschnitte und Anhangsschlüssel <a id="41-sections-and-attachment-keys"></a>

Das Laden der Konfiguration bewahrt den Bestand an `RULESMD.INI` → `LANGRULE.INI` → Mode INI → Map INI-Layering und `[Child]:[Base]` Vererbung und fügt sieben offene Katalogabschnitte hinzu, die über [ini_value.rs](../src/rules/ini_value.rs) analysiert werden (fehlende Schlüssel verwenden Konstruktorstandards; außerhalb des Bereichs liegende oder fehlerhafte Werte klemmen oder protokollieren eine Diagnose und überspringen sicher ohne `unwrap`):

* **Katalogabschnitte**: `[VeraBehaviors]`, `[VeraRules]`, `[VeraEffects]`, `[VeraConditions]`, `[VeraRecorders]`, `[VeraOperators]`, `[VeraButtons]`
* **Anhangsschlüssel**: TechnoTypes `Vera.InitialBehaviors=`, `Vera.Rules=`, `Vera.ButtonSlots=`; Sprengkopftypen `Vera.AttachBehaviors=`, `Vera.RemoveByMark=`, `Vera.DetonateEffects=`; Waffentypen `Vera.FireConditions=`, `Vera.FireEffects=`, `Vera.SpawnFireEffects=`; Kartenausschnitte `[VeraMapRules]`, `[VeraGroups]`, `[VeraSpatialRegions]`

Alle Regeln oder Kartenebenen, die diese Abschnitte oder Schlüssel enthalten, schalten `RuleSet::vera_behaviors()` automatisch ein.

### 4.2 Vier Beispiele <a id="42-four-examples"></a>

#### Beispiel 1: Trefferziele aufzeichnen und passende Einheiten bei Ablauf erzeugen <a id="example-1-record-hit-targets-and-spawn-matching-units-on-expiry"></a>

```ini
[VeraRecorders]
1=RecHitTargets

[RecHitTargets]
Recorder.Type=HitTargetTypes
Recorder.TargetVar=Actor.VarTargetList
Recorder.Flush=OnExpire

[VeraBehaviors]
1=BH_RecordHitTargets
2=BH_GiftBoxOperator

[BH_RecordHitTargets]
Duration=100
Recorder=RecHitTargets
Rules=R_OnExpireGiftBox

[VeraRules]
1=R_OnExpireGiftBox

[R_OnExpireGiftBox]
Event0=OnBehaviorExpire
Condition0=ActorHasNoMark:GiftLocked
Effects=EF_AddGiftOperator,EF_CreateGiftUnit

[VeraOperators]
1=OP_OverrideGiftTypes

[OP_OverrideGiftTypes]
Direction=Outbound
Priority=100
TargetEffect=EF_CreateGiftUnit
TargetSlot=CreateUnit.Types
Op=Override
SourceVar=Actor.VarTargetList

[BH_GiftBoxOperator]
Duration=5
Operators=OP_OverrideGiftTypes

[VeraEffects]
1=EF_AddGiftOperator
2=EF_CreateGiftUnit

[EF_AddGiftOperator]
Type=AddBehavior
Behaviors=BH_GiftBoxOperator
Target=Host

[EF_CreateGiftUnit]
Type=CreateUnit
CreateUnit.Types=HTNK              ; Default fallback if VarTargetList is empty
CreateUnit.InheritMarks=yes
Target=Host
```

#### Beispiel 2: Erlittenen Schaden aufzeichnen und „Gesamt + 114“ in einem Bereich anzeigen <a id="example-2-record-damage-taken-and-reflect-total-114-in-an-area"></a>

```ini
[VeraRecorders]
1=RecDamageTaken

[RecDamageTaken]
Recorder.Type=DamageTakenTotal
Recorder.TargetVar=Actor.MyTakenDamageAmount
Recorder.Flush=OnExpire

[VeraBehaviors]
1=BH_StoreDamageAndBurst
2=BH_EnemyDamageOperator

[BH_StoreDamageAndBurst]
Duration=100
Recorder=RecDamageTaken
Rules=R_BurstOnExpire

[VeraRules]
1=R_BurstOnExpire

[R_BurstOnExpire]
Event0=OnBehaviorExpire
Effects=EF_BurstSearchEnemies

[VeraOperators]
1=OP_AddTakenDamage

[OP_AddTakenDamage]
Direction=Inbound
TargetEffect=EF_DoBurstDamage
TargetSlot=ModifyHealth.Amount
Op=Add
; Compiled at load time to fixed-point linear expression: invoker total + 114
ValueExpr=Invoker.MyTakenDamageAmount + 114

[BH_EnemyDamageOperator]
Duration=2
Operators=OP_AddTakenDamage

[VeraEffects]
1=EF_BurstSearchEnemies
2=EF_ApplyBurstToEnemy
3=EF_DoBurstDamage

[EF_BurstSearchEnemies]
Type=SearchArea
Radius=5.0
AffectsHouse=Enemies
SearchTargetEffects=EF_ApplyBurstToEnemy

[EF_ApplyBurstToEnemy]
Type=Sequence
Effects=EF_AttachBurstOp,EF_DoBurstDamage

[EF_AttachBurstOp]
Type=AddBehavior
Behaviors=BH_EnemyDamageOperator

[EF_DoBurstDamage]
Type=ModifyHealth
ModifyHealth.Mode=Damage
ModifyHealth.Amount=0              ; Base 0 damage; inbound operator adds MyTakenDamageAmount + 114
Warhead=SSAOT
```

#### Beispiel 3: Zerstöre zwei Brücken UND betrete eine Zone, um einen Stock-Trigger abzufeuern <a id="example-3-destroy-two-bridges-and-enter-a-zone-to-fire-a-stock-trigger"></a>

```ini
[VeraGroups]
GRP_KeyBridges=Spatial:WP_BridgeA,Spatial:WP_BridgeB

[VeraSpatialRegions]
REG_SecretZone=CellRadius:WP_LZ,3.0

[VeraMapRules]
1=MR_SabotageComplete

[MR_SabotageComplete]
Host=World
Difficulty=Easy,Medium,Hard
EventLogic=AllOf
Event0=Group:GRP_KeyBridges:AllOnce:OnBridgeCollapsed   ; Fires when both bridges collapse, latched
Latch0=yes
Event1=Spatial:REG_SecretZone:OnZoneEnter               ; Waits across frames for unit entry, latched
Latch1=yes
Condition0=TargetHouse:Allies
Effects=EF_BridgeStockReinforce

[VeraEffects]
1=EF_BridgeStockReinforce

[EF_BridgeStockReinforce]
Type=BridgeLegacyTrigger                                ; Forces stock trigger in TriggerRuntime
LegacyAction=ForceTrigger
TriggerId=01000012
```

#### Beispiel 4: Schaltfläche „Aktive Fähigkeit der Einheit“. <a id="example-4-unit-active-ability-button"></a>

```ini
[VeraButtons]
1=BTN_Overdrive

[BTN_Overdrive]
UILabel=GUI:BtnOverdrive
Cameo=OVERDRIV
Cursor=SelectSelf
CooldownVar=Actor.CD_Overdrive
CooldownFrames=150
Cost=500                             ; Deducts Credits from the ordering house

[VeraBehaviors]
1=BH_OverdriveHost
2=BH_OverdriveBuff

[BH_OverdriveHost]
HoldDuration=yes
ShowButtons=BTN_Overdrive
Rules=R_CastOverdrive

[VeraRules]
1=R_CastOverdrive

[R_CastOverdrive]
Event0=OnButtonClick:BTN_Overdrive
Condition0=ActorHasNoMark:OverdriveActive
Effects=EF_ApplyOverdriveBuff

[BH_OverdriveBuff]
Duration=90
Mark.Names=OverdriveActive
Status.ROFMultiplier=1.5
Status.SpeedMultiplier=1.35
Paintball.Color=0,200,255
Paintball.Intensity=0.4
```

---

## 5. Phobos, Stock Trigger und Mode-Systemintegration <a id="5-phobos-stock-trigger-and-mode-system-integration"></a>

### 5.1 Phobos `[AttachEffectTypes]` in die Unified Runtime kompilieren <a id="51-compiling-phobos-attacheffecttypes-into-the-unified-runtime"></a>

`rules::phobos_ae_compiler` senkt [attach_effect.rs](../src/rules/attach_effect.rs) Definitionen in der Engine-IR zur Ladezeit ab:

| Phobos-Schlüssel | Motorziel | Notizen |
|---|---|---|
| `Duration`, `Duration.ApplyFirepowerMult`, `Duration.ApplyArmorMultOnTarget` | `BehaviorDef.duration` + Skalierung anhängen | Löst die endgültige Ganzzahldauer zum Zeitpunkt des Anhängens auf |
| `Cumulative`, `Cumulative.MaxCount`, `AttachEffect.CumulativeSourceMaxCount`, `CumulativeRefreshAll*`, `ReplaceLongerDuration` | `BehaviorDef.cumulative` + `RefreshTimerPolicy` | Behält globale/Quell-Stack-Obergrenzen und Aktualisierungsfilterung bei |
| `InitialDelays`, `Delays`, `RecreationDelays`, `DurationOverrides` | Timings verzögern und neu erstellen | Konserviert Phobos vierstufige `AttachEffectClass::AI()` Befehl |
| `Powered`, `PenetratesIronCurtain`, `PenetratesForceShield` | Online-Power-Gate + `penetrates` | Wird angehalten, wenn der Besitzer die Stromversorgung verliert, und wird bei Wiederherstellung wieder aufgenommen |
| `AffectTypes`, `IgnoreTypes`, `AffectsTarget`, `Groups`, `AllowTransfer*` | `attach_condition` + `groups` + `inheritable` | Vor der Anbringung und Übertragung geprüft |
| `Animation*`, `CumulativeAnimations*`, `Tint.*` | `AttachAnimation` / `Paintball` | Exportiert als `PresentationEffect` zu Ehren von `Hides`/`Temporal`/`Paused` |
| `FirepowerMultiplier`, `ArmorMultiplier*`, `SpeedMultiplier`, `ROFMultiplier*`, `WeaponRange.*`, `Crit.*`, `Cloakable`, `ForceDecloak`, `DisableWeapons`, `Unkillable` | Gefaltet in `ComputedStatBlock`; Bedingte `ArmorMultiplier` Treffer-Animationskarten zu `OnHitBy` + Abklingzeit; `Unkillable` wird zu `PreventDeath` | zugeordnet Konvertiert `f64` Faktoren zur Kompilierzeit in `SimFixed` und verifiziert sie anhand vorhandener Regressionsfixierungen; bewahrt `ROFMultiplier.ApplyOnCurrentTimer` |
| Alle 18 `DiscardOn` Flaggen (`Entry`, `Move`, `Stationary`, `Drain`, `InRange`, `OutOfRange`, `Firing`, `Selling`, `Undeploying`, `Harvesting`, `InvokerDie`, `Ammo`, `Health`, `Mission`, `LandType`, `Sequence`, `ReceivedDamage`, `OwnerChange`) | Zusammengestellt in untergeordneten **`DiscardRule`** Einträgen | Konvertiert Polling-Flags in ereignisgesteuerte `DropBehavior(Self, Discarded)` Trigger |
| `ExpireWeapon*`, `RevengeWeapon*`, `ReflectDamage*` | Kompiliert in Inline-`RuleDef`-Einträgen | Lösen Sie `LaunchWeapon` auf `OnBehaviorExpire`, `OnKilled` und `OnTakeDamage`/`OnHitBy` | aus
| Waffentore `AttachEffect.Required*` / `Disallowed*` | Zusammengestellt in Waffe `ConditionDef` | Durch [fire_error.rs](../src/sim/combat/fire_error.rs) | überprüft

`LaserTrail.Type` bleibt wie in [phobos-attach-effect.md](phobos-attach-effect.md) dokumentiert schreibgeschützt, bis ein Trail-Eigentümer existiert. Sobald alle bestehenden Phobos AE-Tests mit identischen Ergebnissen auf dem neuen Backend bestanden haben, entfernt ein einzelner PR die alte `sim/attach_effect.rs`-Laufzeit und hebt das `#[cfg(feature = "phobos")]`-Gate von AE auf.

### 5.2 Drei Brückenpunkte mit Bestand ``TriggerRuntime` <a id="52-three-bridge-points-with-stock-triggerruntime"></a>

1. **Gemeinsame Emission von Simulationsereignissen**: Schadens-, Tötungs-, Zelleneintritts-, Produktions-, Gefangennahme- und Superwaffen-Hooks werden einmal in ihrem eigenen Modul emittiert; Welche Engine auch immer aktiviert ist, abonniert sie.
2. **Gemeinsame Szenariovariablen**: `VarScope::Campaign(0..50)` und `VarScope::Match(0..100)` werden direkt auf `globals_set` und `locals_set` in [trigger_runtime.rs](../src/sim/trigger_runtime.rs) abgebildet, wodurch neue Regeln die Überwachung von Bestandskennzeichenänderungen über `OnVarChanged` ermöglichen.
3. **Gegenübereinstimmungen**: `BridgeLegacyTrigger` kann einen Standardauslöser aktivieren, deaktivieren oder erzwingen, und erweiterte Skriptaktionen können neue Verhaltensweisen oder Effekte auf Entitäten, Häuser oder Regionen anwenden.

### 5.3 Integration mit dem Mode Rework <a id="53-integration-with-the-mode-rework"></a>

Zusammen mit [Mode Rework Plan](zh-CN/mode-core-plan.md) wird diese Engine an drei Punkten in den Moduskern eingebunden:

1. **Aktivierung über `MatchSpec` / `RulePolicy`**: Spielmodi und Multiplayer-Kampagnenmanifeste können aktivierte Regelsätze über `MatchSpec` / `RulePolicy` deklarieren, ohne dass `sim/` fest codierte Modusaufzählungen hinzugefügt werden müssen.
2. **Backing `ScenarioDirector`**: Fungiert als Ausführungs-Backend für den geplanten Hook auf Modusebene `ScenarioDirector` und verwaltet benutzerdefinierte Siegbedingungen, Wellenlogik und modusspezifische Spielregeln über `HostScope`, `RuleDef` und `BehaviorDef`, wobei alle maßgeblichen Zustände in `BehaviorWorld` und `GameSnapshot` gespeichert und gehasht werden.
3. **Freigabe von `ControlAuthority` und `LocalViewIdentity`**: `OnButtonClick` verwendet die dreistufige Validierung von `ControlAuthority` und die umfassende Zuordnung von `CommandCapability` (`UnitsOnly` vs. `FullControl`), während `OnSelect` und UI-Projektionen nur von `LocalViewIdentity` gelesen werden.

---

## 6. Phasenweiser Implementierungsplan (Phase 0 – Phase 6, B01–B20) <a id="6-phased-implementation-plan-phase-0-phase-6-b01b20"></a>

```mermaid
flowchart LR
    P0["Phase 0: Catalogs, Data Switch & Snapshots (B01-B03)"]
    P1["Phase 1: Single-Actor Lifecycle & Basic States (B04-B06)"]
    P2["Phase 2: Event Bus, 24 Effects, Force & SearchArea (B07-B09)"]
    P3["Phase 3: 5 Host Scopes, AllOf Latch, Recorder & Operators (B10-B12)"]
    P4["Phase 4: Presentation UI & Button Lockstep Protocol (B13-B15)"]
    P5["Phase 5: Phobos AE Compiler & Retire Old Runtime (B16-B18)"]
    P6["Phase 6: TriggerRuntime Bridge & 20k Bench Verification (B19-B20)"]

    P0 --> P1 --> P2 --> P3 --> P4 --> P5 --> P6
```

| Phase | Ziel | Schritte | Voraussetzung | Schätzung: PRs | Freigeschaltete Funktionen |
|---|---|---|---|---|---|
| **Phase 0** | Katalogtypen, Datenwechsel, Snapshots, Guards & Baseline | `B01–B03` | Keine | 1 | `rules::behavior_catalog`, `RuleSet::vera_behaviors()`, `BehaviorWorld`, Snapshot-Layout, `--release` 20k-Basislinie |
| **Phase 1** | Lebenszyklus eines einzelnen Akteurs, `TimingWheel`, `ComputedStatBlock`, anfängliche Dauerzustände | `B04–B06` | `Phase 0` | 1–2 | `Duration/HoldDuration/Delay/Interval/Cooldown/Cumulative/Mark`, 21 Einschränkungen, `Status/ImmuneTo/Silence/DamageModifier/PreventDeath` |
| **Phase 2** | Push-Event-Bus, alle Aktor-Trigger, 24 Soforteffekte, `Force` & `SearchArea` | `B07–B09` | `Phase 1` | 2 | Zero-Poll-Ereignisindizierung, vollständige Einheitenauslöser, 24 Effekte, `ExclusiveSlotTable`, `Stand`, `ExternalImpulseTrack` |
| **Phase 3** | Fünf Hostbereiche, `AllOf` Latch, fünf Bereichsvariablen, `Recorder` und typisiert `Operator` | `B10–B12` | `Phase 2` | 1–2 | `World/House/Spatial/Group`, `AllOf+Latch`, On-Demand `RecorderStore`, eingegebene `Operator` Pipeline |
| **Phase 4** | Schreibgeschützt `PresentationEffect`, UI-Projektionen und Tasten-Lockstep-Befehl | `B13–B15` | `Phase 3` | 1 | `Paintball/AttachAnimation/Info/ShowCSF/ShowButton`, `OnSelect` Validierung, `VERA_BEHAVIOR_BUTTON_OPCODE` |
| **Phase 5** | Phobos AE-Compiler & doppelte Laufzeit löschen | `B16–B18` | `Phase 4` | 1–2 | `rules::phobos_ae_compiler` Bestehen aller Phobos AE-Tests, Entfernen von `sim/attach_effect.rs` und AE-Feature-Gates |
| **Phase 6** | Stock-Trigger-Brücke, Modus-Anschluss und 20k-Verifizierung | `B19–B20` | `Phase 5` | 1 | Dreipunkt-`TriggerRuntime`-Brücke, `MatchSpec`/`RulePolicy`/`ScenarioDirector`-Integration, 20k x 30 `--release` Benchmark, Wasm- und Einzelhandelsprüfungen |

### Stufenaufschlüsselung <a id="step-breakdown"></a>

| Schritt | Arbeit | Besitzer-/Zieldateien | Voraussetzung | Außerhalb des Geltungsbereichs | Fertig, wenn |
|---|---|---|---|---|---|
| **B01** | Fügen Sie die 7 Katalogtabellen und `ParamSlot` in `src/rules/behavior_catalog.rs` und `vera_behavior_switch.rs` hinzu, geparst mit `ini_value.rs`, wodurch `vera_behaviors()` auf `RuleSet` verfügbar gemacht wird. | `rules`, [ruleset.rs](../src/rules/ruleset.rs) | Keine | Keine `cfg(feature)` Tore; keine `sim/` oder `map/` Importe in `rules/`; nein `unwrap`. | Retail INI verlässt `vera_behaviors() == false`; Eine fehlerhafte INI protokolliert Abschnitts-/Schlüsselfehler und klemmt/überspringt sicher. |
| **B02** | Fügen Sie `BehaviorWorld` in `src/sim/behavior_engine/mod.rs` hinzu und verbinden Sie es mit [world/mod.rs](../src/sim/world/mod.rs), [snapshot.rs](../src/sim/snapshot.rs) und [world_hash.rs](../src/sim/world/world_hash.rs). | `sim::behavior_engine` | `B01` | Nein `#[serde(flatten)]`; Deaktivierte Übereinstimmungen müssen `0 B` zuweisen und mit vorhandenen Hashes übereinstimmen. | [snapshot-layout.rs](../src/bin/snapshot-layout.rs) baut; Speichern/Laden behält exakt `state_hash()` bei. |
| **B03** | Fügen Sie Layer- und No-Float-Guards in [architecture_guards.rs](../src/architecture_guards.rs) hinzu; Zeichnen Sie `--release` 20k x 30 [sim-bench.rs](../src/bin/sim-bench.rs) Grundlinie auf; Testgruppe über `group_tests tag` anmelden. | [architecture_guards.rs](../src/architecture_guards.rs) | `B02` | Ordnen Sie aktive Objektaktualisierungen nicht neu an. | Der Einzelhandels-Benchmark-Hash stimmt mit der Grundlinie vor der Änderung überein, ohne dass es zu einer Frame-Verlangsamung kommt. |
| **B04** | Implementieren Sie `LiveBehavior` Lebenszyklus, `TimingWheel`, `InitialDelay`, `ReapplyCooldown`, Stapelgrenzen, `Groups`/`Mark`, `OnBehaviorStart`, `OnBehavior` und `OnBehaviorExpire`. | `sim::behavior_engine` | `B03` | Entitäten ohne Verhalten dürfen nicht in das Rad einsteigen oder Puffer zuweisen. | Regressionstests überprüfen Verzögerungen, Abklingzeiten, Ablaufgründe und Stapelobergrenzen. |
| **B05** | Implementieren Sie den 21-Elemente-`ConditionDef`-Evaluator und den `ComputedStatBlock`-Cache, der nur beim Hinzufügen/Entfernen/Einschalten des Verhaltens neu erstellt wird. | `sim::behavior_engine` | `B04` | Keine Verhaltensliste pro Frame bewegt sich innerhalb von Bewegungs- oder Ziel-Hot-Loops. | Alle Bedingungen und Offline-/Online-Stromcache-Neuaufbauten bestehen gezielte Tests. |
| **B06** | Anfängliche Dauerzustände der Leitung: `Status`, `Mark`, `Silence`, `DisableThreatSearch`, `SearchOnAllies`, `ImmuneTo`, `DamageModifier`, `PreventDeath`, `NoSelect`, `NoCommand`, `NoLegalTarget`, `PowerOff`. | `sim` Kampf & Befehle | `B05` | Ändern Sie die Schadensberechnung für Entitäten ohne aktives Verhalten nicht. | Tests, bei denen zuerst nicht bestanden wird, umfassen `PreventDeath` bei 1 PS, `ImmuneTo` mit Überspringen von `OnHitBy`, `DamageModifier` und `PowerOff`. |
| **B07** | Erstellen Sie ein zweistufiges `EventSubscriptionIndex` und verdrahten Sie alle verbleibenden Aktorauslöser: `OnTakeDamage`, `OnHitBy`, `OnAttackedBy`, `OnAimed`, `OnProjectileComing`, `OnBirth`, `OnKilled`, `OnFire`, `OnSpawnFire`, `OnMission`, `OnEntry`/`OnExit`/`OnEntryBy`/`OnExitBy`, `OnBehaviorStack`, `OnHitTarget`, `OnTransportSpace`, `OnLandType`, `OnCrush`, `OnHealthCondition`, `OnHouseTransfer`, `OnAmmoCount`, `OnPlayerMoney`, `OnPlayerPower`, `OnPassengerCount`, `OnStartMoving`, `OnStorage`, `WarheadDetonate`. | `sim::behavior_engine::bus` | `B06` | Ersetzen Sie Änderungsbenachrichtigungen niemals durch regelmäßige Überprüfungen der gesamten Karte. | Mindestens ein Produktionspfadtest pro Triggerauslösung, nur bei tatsächlichen Zustandsübergängen. |
| **B08** | Implementieren Sie den Effektversand mit Tiefen-/Anzahlobergrenzen und allen 24 Soforteffekten (einschließlich `OccupancyGrid`-indiziertem `SearchArea` und 3-Modus `TransferOwnership`). | `sim::behavior_engine::effects`, [occupancy.rs](../src/sim/occupancy.rs) | `B07` | `SearchArea` darf nicht alle Weltentitäten scannen; Die Rekursion darf den Stapel niemals überlaufen lassen. | Rekursive Regelzyklusvorrichtung stoppt sauber bei Großbuchstaben; Mehrschichtige `SearchArea` und Eigentumsübertragungstests bestehen. |
| **B09** | Implementieren Sie `ExclusiveSlotTable` (`Transform`, `OverrideWeapon`, `Teleport`), `ExternalImpulseTrack` (`Force`) und `Stand` verknüpfte Entitäten. | `sim::behavior_engine` | `B08` | `Force` darf sich nicht durch Hindernisse teleportieren oder Geländehöhenprüfungen überspringen. | Doppelvektor-`Force`-Start landet sauber; gestapelt `OverrideWeapon` und `Transform` in Prioritätsreihenfolge abwickeln. |
| **B10** | Implementieren Sie fünf `HostScope`-Arten (`World`, `House`, `Spatial`, `Group`), `AnyOnce`/`AllOnce`/`EachRepeat`, `AllOf(latch_mask)`/`AnyOf` und `LinkedNext`. | `sim::behavior_engine::host` | `B09` | Spawnen Sie keine versteckten Dummy-Einheiten, um Raum- oder Weltregeln zu beherbergen. | Multi-Frame `AllOf+Latch`, 3-Mitglieder-Aggregation `AllOnce` und Schwierigkeitsfilter bestehen. |
| **B11** | Implementieren Sie `VarStore`, `OnCounterCondition`, `Compare`, `RecorderStore` bei Bedarf mit begrenzter Quellentfernung und `RecorderCondition` mit fünf Bereichen. | `sim::behavior_engine::vars`, `recorder` | `B10` | Keine unbegrenzten String-Maps; Leerlauf-20.000-Übereinstimmungen weisen keine Rekorder-Slots zu. | Die Entfernung der Quellenbeschränkung und Roundtrips zum Speichern/Laden von Variablen stimmen mit Hashes überein. |
| **B12** | Implementieren Sie eingegebenes `OperatorPipeline` (`Inbound` / `Outbound`, `ParamSlot`, Festkomma-Ausdrücke); Validieren Sie Beispiel 1 und Beispiel 2 durchgängig. | `sim::behavior_engine::operator` | `B11` | Kein Umschreiben der Zeichenfolge in der INI-Zeile zur Laufzeit. | Beispiel 1 (`CreateUnit` override) und Beispiel 2 (`MyTakenDamageAmount + 114`) bestehen die Failing-First-Tests. |
| **B13** | Schreibgeschützt `PresentationEffect` (`Paintball`, `AttachAnimation`, `PlayAudio`, lokal `OnSelect`, `Info`, `ShowCSF`) mit Präsentation und [added_parts.rs](../src/ui/added_parts.rs) verbinden. | `app::presentation`, [added_parts.rs](../src/ui/added_parts.rs) | `B12` | `PresentationEffect` und `OnSelect` können den Simulationsstatus nicht ändern. | Auswahl-/UI-Änderungen lassen `state_hash()` unberührt; Bindung von `SimEffect` bis `OnSelect` Fehlern beim Laden. |
| **B14** | Fügen Sie `ShowButton`-Projektion, `VERA_BEHAVIOR_BUTTON_OPCODE` (`>= 0x34`, frei von `0x33 TARGET_HOUSE_OPCODE`), `ControlAuthority`-Validierung und `OnButtonClick` hinzu. | [command.rs](../src/sim/command.rs), [world_commands.rs](../src/sim/world/world_commands.rs), `app/input/` | `B13` | Keine Ausführung des Tasteneffekts ohne `ControlAuthority` Autorisierung. | Zwei-Peer-Test: Nicht autorisierte Pakete werden abgelehnt; Gültige Klicks ziehen `Credits` ab und lösen identisch im selben Frame aus. |
| **B15** | Registrieren Sie den neuen Opcode und das Feature-Flag in `MultiplayerAgreement` und [Networking.md](Networking.md); Testen Sie gemischte Räume und Rollbacks. | `net`, [Networking.md](Networking.md) | `B14` | Ändern Sie niemals Draht-Opcodes, ohne die Handhabung gemischter Versionen zu testen. | Der Raum mit gemischter Version wird sauber mit lokalisierter, für den Spieler sichtbarer Meldung abgelehnt. |
| **B16** | Implementieren Sie `rules::phobos_ae_compiler`, das alle 18 `DiscardOn` Flags, `ExpireWeapon`, `RevengeWeapon`, `ReflectDamage`, bedingten `ArmorMultiplier` Animationen und Waffentore abdeckt. | `rules::phobos_ae_compiler` | `B15` | Behalten Sie die Phobos INI-Fallback-Parsing-Toleranzen bei. | Alle bestehenden Phobos AE-Tests laufen gleichermaßen über die einheitliche Engine. |
| **B17** | Verweisen Sie alle Kampf- und Entity-Konsumenten auf `BehaviorWorld`; alte Zeilen `src/sim/attach_effect.rs` (`6,087`) löschen und Status in `game_entity/attach_effect.rs` duplizieren. | `sim::behavior_engine`, [world_receiver.rs](../src/sim/combat/world_receiver.rs) | `B16` | Lassen Sie keine doppelten AE-Laufzeiten im Baum. | Alte Laufzeit gelöscht, [snapshot-layout.rs](../src/bin/snapshot-layout.rs) besteht, alle AE-Regressionen bleiben grün. |
| **B18** | Entfernen Sie `#[cfg(feature = "phobos")]` Gates aus AE-Pfaden, damit [phobos_switch.rs](../src/rules/phobos_switch.rs) AE aus INI-Daten in Standard-Builds aktiviert; Update [phobos-attach-effect.md](phobos-attach-effect.md). | [ruleset.rs](../src/rules/ruleset.rs), [phobos_switch.rs](../src/rules/phobos_switch.rs) | `B17` | Die Einzelhandelsregeln müssen Phobos AE fernhalten. | Der Standard-Build ohne `--features phobos` übergibt die vollständige AE-Suite; Einzelhandelstests bleiben davon unberührt. |
| **B19** | Implementieren Sie die drei Brückenpunkte mit [trigger_runtime.rs](../src/sim/trigger_runtime.rs) (Ereignisse, `globals_set`/`locals_set`, `BridgeLegacyTrigger`) und verbinden Sie `MatchSpec` / `RulePolicy` und das `ScenarioDirector` Backend. | `sim::behavior_engine::bridge`, [trigger_runtime.rs](../src/sim/trigger_runtime.rs) | `B18` | Unterbrechen Sie keine bestehenden Einzelhandelskampagnen und lösen Sie keine Scharmützel aus, die eine Regression auslösen. | Hybrid-Kartentest (stock Globale Auslösung einer neuen Regel, neue Regel, die einen Stock-Trigger erzwingt) und `ScenarioDirector` Modusregeln bestanden. |
| **B20** | Zyklus-/Diagnoseprüfungen zu [headless_scenario.rs](../src/headless_scenario.rs) hinzufügen; Führen Sie 20k x 30 `--release` [sim-bench.rs](../src/bin/sim-bench.rs), [wasm.yml](../.github/workflows/wasm.yml) Build-Check und Einzelhandels-INI-Suite aus. | Vollständige Integration | `B19` | Keine `SKIPPED` Einzelhandelsschecks oder verpassten Rahmenbudgets. | Alle Metriken und Einschränkungen von Abschnitt 7 sind erfüllt. |

---

## 7. Leistungsziele, Grundregeln und Arbeitsablauf <a id="7-performance-targets-core-rules-and-workflow"></a>

### 7.1 `--release` Benchmark-Ziele (20.000 Einheiten, 30 Häuser) <a id="71---release-benchmark-targets-20000-units-30-houses"></a>

Gemessen über [sim-bench.rs](../src/bin/sim-bench.rs) mit festen Samen:

| Benchmark | Arbeitsbelastung | Ziel |
|---|---|---|
| Deaktivierte Grundlinie | Einzelhandelsregeln, 20.000 Einheiten x 30 Häuser | **`0.00 ms/frame`** zusätzliche CPU, **`0 B`** zusätzlicher RAM, identischer End-Hash |
| Cache & Radstufe | 20.000 Einheiten mit der Aufschrift `ComputedStatBlock` + 2.000 Einheiten mit der Aufschrift `TimingWheel` | **`< 0.8 ms/frame`** insgesamt |
| Kampfereignis platzt | 500 Treffer in einem Tick, abgefeuert von `OnTakeDamage` / `OnHitBy` / Operatoren, Ruhezustand | **`< 0.6 ms/frame`**, keine Arbeit an inaktiven Einheiten |
| Gebietssuche | 200 `SearchArea` Anrufe (5-Zellen-Radius) in einem Frame | **`< 0.5 ms/frame`** über `OccupancyGrid` |
| Residenter Speicher | 2.000 aktive Einheiten (3 Stapel) / alle 20.000 Einheiten (4 Stapel + 2.000 Rekorder) | **`< 4 MiB`** / **`< 24 MiB`** |
| Zyklischer Regelgraph | Selbstauslösender Zyklus mit 100 Knoten | Deterministische Abschaltung bei Tiefen-/Aktionsobergrenze, Null-Stack-Überlauf |

### 7.2 Kerneinschränkungen <a id="72-core-constraints"></a>

1. Versenden Sie alles in Standard-Builds, die zur Laufzeit durch `RuleSet::vera_behaviors()` geschützt sind, niemals durch `cfg(feature = "...")`.
2. Verwenden Sie innerhalb der Simulation nur `SimFixed` und `InternedId`. Fehlerhafte INI-Werte sicher klemmen/protokollieren statt `unwrap`/`expect`.
3. Aktualisierungen von Zustandsübergängen und räumlichen Indizes vorantreiben; Fügen Sie niemals vollständige Kartenscans pro Tick hinzu.
4. Halten Sie `LAYER_RULES` intakt und behalten Sie eine einzelne Verhaltens-/AE-Zustandsmaschine in der gesamten Codebasis bei.
5. Serialisieren Sie alle autorisierenden Zustände in `save_codec` und `world_hash`; Markieren Sie abgeleitete Caches `#[serde(skip)]` und validieren Sie Neuerstellungen beim Laden.
6. `OnSelect` auf lokale Darstellung beschränken; Route `OnButtonClick` über `VERA_BEHAVIOR_BUTTON_OPCODE`, `ControlAuthority` und [Networking.md](Networking.md).
7. Sorgen Sie dafür, dass Linux-, macOS-, Windows- und [wasm.yml](../.github/workflows/wasm.yml)-Builds durchgehend umweltfreundlich sind.

### 7.3 Entwicklungsworkflow <a id="73-development-workflow"></a>

1. Verzweigen Sie kleine Slices aus dem abgerufenen `origin/main` und folgen Sie [AGENTS.md](../AGENTS.md): Schreiben Sie 1–3 fehlgeschlagene Regressionstests, bevor Sie jedes Slice implementieren.
2. Führen Sie Cargo nur über `python -m tools.cargo_run -- <args>` aus und registrieren Sie neue Testmodule mit `python -m tools.group_tests tag` in [Cargo.toml](../src/Cargo.toml).
3. Überprüfen Sie [snapshot-layout.rs](../src/bin/snapshot-layout.rs) bei Snapshot-Bearbeitungen, führen Sie `--release` `sim-bench` vorher/nachher bei Hot-Path-Bearbeitungen aus und führen Sie Einzelhandelsprüfungen mit `VERA20K_REQUIRE_RETAIL_INI=1` und `VERA20K_REQUIRE_RETAIL_ASSETS=1` mit Null `SKIPPED` durch.
