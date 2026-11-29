---
layout: default
title: "Unterirdische Einheiten und Ares-Grabungseffekte"
lang: de
---

# Unterirdische Einheiten und Ares-Grabungseffekte <a id="subterranean-units-and-ares-dig-effects"></a>

[English](../ares-subterranean.md) · [简体中文](../zh-CN/ares-subterranean.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Keine Ausgrabungen vom Typ „Yuri's Revenge“ im Einzelhandel, aber `gamemd.exe` trägt immer noch Tiberian Suns unterirdischen Motor, `TunnelLocomotionClass`. VERA20K portiert es in jedem Build, sodass ein Mod es auswählen kann:

```ini
[DIGGER]                                              ; rulesmd.ini VehicleType
Locomotor={4A582743-9839-11D1-B709-00A024DDAFD1}      ; Tunnel (Phobos alias: Tunnel)
MovementZone=Subterannean
ROT=8                                                 ; dig-in/dig-out time is 64/ROT frames

[General]
TunnelSpeed=1        ; scales the sink and rise speed, divides the dig-in time (default 1.0)

[AudioVisual]
DigSound=...         ; played as the unit digs in and out (retail: the nuke siren)
Dig=...              ; anim spawned as it digs in and out (retail: unset)
```

In VERA20K ist `MovementZone=Subterranean` ein Alias ​​für die Einzelhandelsschreibweise `MovementZone=Subterannean`.

Theater-INIs-Gate, an dem eine Einheit mit [TileSetNNNN] AllowBurrowing= auftauchen kann (Standard: ja).

## Was das Gerät macht <a id="what-the-unit-does"></a>

Ein Bewegungsbefehl durchläuft den Einheitensetzer. Eine Fahrt mit weniger als 12 Zellen, deren Bodenroute günstig ist, ein Ziel auf einer Brücke oder eine Zelle, die das Eingraben verweigert (ein Gebäude, ein Geländeobjekt, ein Hang, eine Brücke oder `AllowBurrowing=no`), fährt auf der Oberfläche: Ein Antrieb übernimmt bis zum Stoppen. Jede andere Reise gräbt:

1. Das Gerät dreht sich in Richtung des Ziels, greift dann auf 64 / ROT / TunnelSpeed Frames ein und spielt DigSound und `Dig` ab;
2. es sinkt auf 256 Leptonen unter Null und verlässt seine Zelle;
3. es bewegt sich in einer geraden Linie, 19 Leptonen pro Rahmen, unter jeder Zelle;
4. In der Nähe des Ziels taucht es auf oder, wenn seine eigene Zelle blockiert ist, zielt es erneut auf eine nahegelegene passierbare Zelle (keine Zelle zerstört sie mit `C4Warhead`);
5. Es erhebt sich zum Boden, gibt den Blick um sich herum frei und gräbt nach `64 / ROT` Frames aus, dann bleibt es stehen.

Im Untergrund befindet es sich in keiner Zellliste, daher wird es von nichts gescannt, zerstört, beschädigt, chronologisch verschoben oder mit EMPs versehen. Seine Schicht ist die Untergrundschicht, sodass Waffen nicht auf sie schießen können, und sie zeichnet eine Welle, die eine Sensorabfrage als verborgen ansieht. Während des Grabens kann nicht abgefeuert werden. Eine Oberflächenbearbeitungseinheit, die einen neuen Auftrag erhält, stellt den Auftrag in die Warteschlange und beendet die Oberflächenbearbeitung zuerst. Eine Kriegsfabrik treibt ein Tunnelprodukt auf einem Drive aus ihrer Bucht, genau wie ein Chrono Miner.

## Ares-Dig-Effekte <a id="ares-dig-effects"></a>

Wenn ein Spiel Ares ([Ares](ares.md)) spielt, lässt jeder Build einen TechnoType seine Grabungseffekte auswählen:

```ini
[DIGGER]
DigInSound=...    ; replaces DigSound while digging in; `none` silences it
DigOutSound=...   ; replaces DigSound while surfacing
DigIn=...         ; replaces Dig while digging in; `none` spawns nothing
DigOut=...        ; replaces Dig while digging out
```

Ein nicht gesetzter Schlüssel behält den Wert `[AudioVisual]`. Ares verwandelt auch ein Eingraben ohne Ziel in einen sofortigen Stopp statt in eine Abzweigung zum Kartenursprung.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/locomotor_type.rs`: die Tunnel-CLSID (`0x007E9A50`) und der Phobos-Alias. `rules/ruleset.rs`, `rules/rules_type_references.rs`: `TunnelSpeed` (`0x0066EDA9`, Konstruktor 1.0) und `Dig` (`0x0066A59B`). `map/theater.rs`: `AllowBurrowing` (`0x00546177`).
- `sim/movement/tunnel_movement.rs`: der Klassenstatus, seine Timer, Arithmetik und die beiden Zeichenabfragen – `Draw_Matrix 0x00729B40` (`draw_tilt`) und `Z_Adjust 0x00729E50` (`draw_z_adjust`: 45 native Z-Zeilen in voller Tiefe plus die Tiefe des Besitzers unter dem Boden in Bildschirmzeilen). `app/presentation/instances/foot_depth.rs` speist Letzteres in den Bewegungsterm von `FootClass::GetZAdjustment` ein, und `app/presentation/instances/units.rs` speist Ersteres in `GroundPose` ein. `sim/movement/tunnel_process.rs`: Process (`0x00728E30`), Move_To (`0x00728AF0`), Stop_Moving (`0x00728C00`), CellClass's Burrow Test (`0x00486FF0`), der Unit Setter's Tunnel Arm (`0x007427C0`) und `AStarAttempt` (`0x00746000`).
- Verbraucher: die Untergrundschicht (`sim/world/display_registry.rs`, `In_Which_Layer 0x0072A1A0`), der visuelle Charakter (`sim/game_entity.rs`, `0x007291D0`), FIRE_MOVING (`sim/combat/fire_error_world.rs`, `0x0072A1C0`), der auftauchende NavQueue-Arm (`sim/movement/track_path.rs`, `0x007422F7`), der Ausgang der Kriegsfabrik (`0x0044DEDD`) und ein unter der Erde ankommendes Verstärkungsteam für den gesamten Tunnel (`sim/team_script_vm/reinforcements.rs`, `0x0065E2D3..0x0065E404`).
- Ares: `rules/ares_techno_type.rs` liest die vier Schlüssel; `sim/movement/tunnel_process.rs` spielt sie ab (`PlayDigEffects`, Ares.dll `0x100443E0`, von den Hooks `0x728EF0`, `0x7292CF`, `0x7297C4`, `0x7299A9`) und portiert den Null-Ziel-Fix (`0x1005D500`, Hook `0x72920C`). Der fünfte Haken, `0x7293DA`, sitzt in `ProcessDiggingIn` (`0x00729370`), den nichts aufruft.

## Nicht abgedeckt <a id="not-covered"></a>

- Die Bewegungsbefehle eines Tunnel-Infanteristen.
- Der Leerlaufarm von `Draw_Matrix 0x00729B40` multipliziert die Neigungsmatrix der Zelle (`0x007559B0`) in die Verkleidung; VERA zeichnet eine Idle-Tunnel-Einheitsebene auf einer Rampe. Das neue Laufwerk ist `Force_New_Slope` (`0x00742BE3`).
- Eine Speicherung während einer zeitgesteuerten Ausgrabungsphase setzt die Phase fort, in der Natives Laden sie neu startet (`0x0072A150`).
