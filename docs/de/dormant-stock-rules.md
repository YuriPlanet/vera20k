---
layout: default
title: "Der Einzelhandel lässt die Lagerregeln aus"
lang: de
---

# Der Einzelhandel lässt die Lagerregeln aus <a id="stock-rules-retail-leaves-off"></a>

[English](../dormant-stock-rules.md) · [简体中文](../zh-CN/dormant-stock-rules.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


gamemd liest einige Regelschlüssel, die die Einzelhandels-INIs niemals einschalten. Ein Mod oder eine Karte, die sie festlegt, erhält in jedem Build auch das Verhalten von gamemd in VERA. Die Erweiterungsteile, die denselben Code einbinden, werden mit dem Kettendokument ihrer Erweiterung aufgelistet.

## Angreifer <a id="assaulters"></a>

```ini
[SomeInfantry]
Assaulter=yes   ; default no; retail sets it on no infantry (Boris, Tanya, the SEAL say no)
```

Ein Infanterist, der kein `Occupier=`, sondern ein `Assaulter=` ist, darf ein Garnisonsgebäude betreten, dessen Haus nicht zu seinem eigenen oder Verbündeten zählt, solange sich jemand darin befindet (`BuildingClass::CanBeOccupiedBy @ 0x00457CE0`, `0x00457DAD..0x00457DD3`). Der Spieler erhält die gleiche Enter-Cursor- und Capture-Befehl wie für einen Besatzer. Als er das Gebäude erreicht (`InfantryClass::AddGarrisonOccupant @ 0x00522910`, `0x00522A09..0x00522A45`):

- Jeder Insasse wird als letzter an erster Stelle durch `BuildingClass::KillOccupants @ 0x004585C0` getötet: Die `AssaultAnim=` der Primärwaffe des Angreifers wird an der Schussöffnung dieses Insassen abgespielt (`MuzzleFlash<n>=` im Bild, ZAdjust -200), und der Insasse verlässt das Spiel ohne Todesanimation;
- gamemd-Bücher töten jeweils falsch herum: Der Record_The_Kill des Angreifers läuft mit dem Insassen als Mörder (`0x004586D6`). Das Haus des Bewohners erhält den Kill und das Haus des Angreifers einen Verlust, und der Bewohner erhält die Erfahrung;
- das Gebäude behält seinen Besitzer; Ein ziviles Gebäude kehrt bei seiner nächsten KI in sein ziviles Haus zurück, beispielsweise wenn seine Bewohner es verlassen.
- Der Angreifer geht nicht hinein: Er lässt sein Ziel fallen und rennt aus dem Gebäude.

Code: `sim::passenger::can_dock_occupier_garrison`, `add_garrison_occupant` und `passenger::garrison_eject::kill_building_occupants`. Bei Ares begrenzt `Assaulter.Level` die Gebäude, die ein Angreifer erobern darf, und der Kill wird ihm zugewiesen ([ares-transports.md](ares-transports.md), [ares-bugfixes.md](ares-bugfixes.md)).

## Mit einem Klick eine Bombe zünden <a id="detonating-a-bomb-on-a-click"></a>

```ini
[CombatDamage]
CanDetonateTimeBomb=no   ; default no; retail no
CanDetonateDeathBomb=no  ; default no; retail no
```

Gelesen von `RulesClass::ReadCombatDamage` (`0x0066C545`, `0x0066C564`). Wenn einer eingeschaltet ist, wählt der Spieler eine Einheit aus, die eine Bombe allein auf das Haus des Spielers trägt, und klickt darauf: Der Cursor befindet sich auf den Abrissbildern (Aktion 0x37) und die Bombe explodiert sofort (`TechnoClass::What_Action_OnObject` `0x006FFF8D..0x00700003`). Der Besitzer der Einheit wird nicht gefragt, daher funktioniert auch ein ausgewählter Feind. Eine Todesbombe gibt es nur mit Ares, daher verwendet ein Spiel ohne Ares nur `CanDetonateTimeBomb`. Stattdessen entschärft ein Ingenieur sein eigenes bombardiertes Selbst.

Der Klick sendet das DETONATE-Ereignis (Opcode 0x0A, das Objekt-Token des Trägers, das Haus der Bombe im Header; `FootClass::ClickedAction_Object` `0x004D7616`). Sein Ausführen (`0x004C7823`) lässt die Planungsmarker des Trägers fallen und zündet die Bombe (`BombClass::Detonate @ 0x00438720`, lautlos für einen Träger in der Schwebe).

Nicht dargestellt: ein Flugzeug oder Gebäude, das die Bombe trägt, und eine Heilereinheit, die zuerst über sich selbst antwortet. Code: `sim::bomb` (`bomb_detonate_action`, `execute_detonate_event`), `app::input::context_order::self_detonates`.

## Viszeroide <a id="visceroids"></a>

```ini
[General]
SmallVisceroid=VISC_SML  ; retail names both types but defines neither
LargeVisceroid=VISC_LRG

[VehicleTypes]
900=VISC_SML

[VISC_SML]
SmallVisceroid=yes   ; UnitType key, default no
; or LargeVisceroid=yes
```

Eine Einheit, deren Typ `SmallVisceroid=` oder `LargeVisceroid=` festlegt, führt UnitClass::UpdateVisceroid @ 0x00737180 in ihrer KI aus, nachdem sie geschossen und gedreht hat (0x0073666B..0x00736685):

- sein Leerlauf-Frame-Zyklus: Unterhalb des Stufenwerts 90 nimmt ein Wert `% 30 == 29` einen neuen `RandomRanged(0, 2) * 30` an; bei 90 oder mehr beginnt ein Wert `% 5 == 4` bei eins neu und die Aktualisierung endet dort (Szenario wird gezogen);
- während es sich bewegt, nichts weiter;
- eine kleine Einheit schickt die erste kleine viszeroide Einheit, die sie auf dem Boden einer Nachbarzelle findet (N zuerst), zu sich selbst, es sei denn, diese Einheit hat bereits ein Ziel oder ein Ziel;
- Ohne Ziel oder Ziel wandert es eine Zelle nach der anderen und behält seine Richtung (`+0x6D4`) auf einem `RandomRanged(0, 2)` ungleich 0 bei.

Can_Enter_Cell lässt ein kleines Visceroid in die Zelle einer kleinen Visceroid-Einheit (`0x0073F5B5`) ein, so dass das eine, das über die Zelle gesendet wird, auf das andere gelangt. gamemd hat keine Zusammenführung: Die beiden teilen sich dann eine Zelle und bleiben klein. Mit Ares verschmelzen sie zu `LargeVisceroid=` ([ares-tiberium.md](ares-tiberium.md)). Code: `sim::visceroid`, aufgerufen von der Einheits-KI in `world::object_turn` und `world::object_entry`.
