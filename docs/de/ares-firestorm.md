---
layout: default
title: "Optionale Ares-Feuersturmwände"
lang: de
---

# Optionale Ares-Feuersturmwände <a id="optional-ares-firestorm-walls"></a>

[English](../ares-firestorm.md) · [简体中文](../zh-CN/ares-firestorm.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ares 3.0 bringt die Feuersturmwand von Tiberian Sun als Superwaffe (`Type=Firestorm`, SW_Firewall) zurück, die die Gebäudeteile eines Hauses `Firestorm.Wall=` mit Strom versorgt, während es leer wird. Ein Spiel, das `ares.mix` ausliefert, liest die folgenden Schlüssel in jedem Build ([Ares](ares.md)); Andere Spiele behalten die Standard-`FirestormWall=`-Pfade bei.

```ini
[SuperWeaponTypes]
0=FirestormSpecial

[FirestormSpecial]
Type=Firestorm                  ; Action=None, UseChargeDrain=yes and
RechargeTime=2                  ;   SW.CreateRadarEvent=no are forced
SW.ChargeToDrainRatio=1.0       ; the common charge-drain keys apply

[GAFWLL]                        ; BuildingType
Firestorm.Wall=yes              ; a section of the firestorm wall
GuardRange=8                    ; how far a placed section links (cells)
IgnoresFirestorm=no             ; any ObjectType: the firestorm spares it

[AudioVisual]
FirestormActiveAnim=GAFSDF_A    ; defaults: Find of these four names on
FirestormIdleAnim=FSIDLE        ;   the rulesmd.ini pass
FirestormGroundAnim=FSGRND      ; a victim below 100 leptons
FirestormAirAnim=FSAIR          ; a higher one

[CombatDamage]
FirestormWarhead=               ; unset: C4Warhead=

[General]
DamageToFirestormDamageCoefficient=0.0 ; drain frames lost per point of damage
```

## Was es bewirkt <a id="what-it-does"></a>

Der Feuersturm eines Hauses ist aktiv, während sein Feuersturm-Super entladen wird, oder nach dem Auslösen von Aktion 92 (Feuersturm aktivieren), bis Aktion 93, das Ende des Entzugs, sein Verlust oder Halten, ein zweiter Klick oder niedrige Energie (das Haus-Update lässt ihn fallen, wenn das Haus nicht mehr genügend Energie hat). Jede Änderung aktualisiert jeden Abschnitt des Repräsentantenhauses:

- Ein Abschnitt zeigt die vier Nachbarn desselben Hauses (Norden, Osten, Süden, Westen) in seinem Körperrahmen, plus 32 im eingeschalteten Zustand. Ein angetriebener Abschnitt, der kein gerades Stück ist, zeigt `FirestormActiveAnim` und flackert mit `FirestormIdleAnim` (eine Szenario-Ziehung pro Update auf Frames, die nicht durch 8 teilbar sind, 1 von 16 startet es).
- Ein angetriebener Abschnitt verbrennt jeden Fuß in seiner Zelle (seine Gesundheit ist `FirestormWarhead`, kein Angreifer, Abwehrmaßnahmen werden ignoriert), und ein Fuß, der in einem steht, verbrennt bei seiner nächsten Aktualisierung; Füße in offenen Transportern und `IgnoresFirestorm=yes`-Typen werden geschont. Eine Verbrennung zeigt die Boden- oder Luftanimation.
- Ein Schuss, dessen Flugbahn einen angetriebenen Abschnitt eines anderen Hauses kreuzt, wird erneut auf dieses Haus gerichtet und sein Abfeuerer kann sein Ziel beim nächsten Scan fallen lassen. Eine Kugel, die in eine solche Zelle eindringt, verbrennt dort, ohne zu detonieren; Ein `Inviso=` Schuss brennt, bevor er platziert wird (was auch immer sein `IgnoresFirestorm=` ist), und sein Abschuss gilt als fehlgeschlagen.
- Ein angetriebener Abschnitt erleidet keinen Schaden: Stattdessen werden `F2I(damage * DamageToFirestormDamageCoefficient)` Frames vom Lade-Timer des ersten Firestorm Super des Hauses abgezogen.
- Infanterie und Fahrzeuge können keinen angetriebenen Abschnitt betreten und durch einen nicht angetriebenen Abschnitt hindurchgehen. Ein angetriebener Abschnitt kann nicht verkauft werden und zeigt keinen Gesundheitsbalken an.
- Jede Änderung endet mit `Update_Pathfinding_1` (RebuildZoneConnectivity `0x0056C510`, aus den beibehaltenen Klassen) und `Update_Pathfinding_2` (`0x00586990`) über den Zellen der Abschnitte, deren Recalc den Gebäudearm von RecalcZoneType erreicht: Ein Abschnitt eines Hauses, dessen Feuersturm im Gange ist, macht seine Zelle unpassierbar (`0x00483D9E`, Ares `10014B70`, Haken `0x483D94`), also die Zone Die Hierarchie verbindet sich nicht mehr über eine mit Strom versorgte Wand. Wenn Sie es fallen lassen, erhält die Zelle ihre Terrain-Klasse zurück. Ein wiederhergestelltes Spiel gibt den Zellen der angetriebenen Abschnitte vor dem Neuaufbau der Navigation wieder die Klasse.
- Das Platzieren eines Abschnitts (durch den Spieler oder den Computer) füllt die Lücke zu einem Abschnitt desselben Hauses oder eines Verbündeten bis zu `GuardRange` Zellen entfernt in jeder geraden Richtung mit neuen Abschnitten, die sich aufbauen; Der Platzierungscursor markiert diese Zellen für einen Abschnitt eines menschlichen Hauses.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ares_firestorm.rs`: RulesExt `+0xF0..+0x108` (`1002AAF0`, `1002A800`); `rules/ares_building_type.rs`: `Firestorm.Wall` (`+0x5D`) und `IsTrench` (`+0x84`); `rules/object_type.rs` und `rules/ares_bullet_type.rs`: die Aktie `IgnoresFirestorm=` (`0x005F92D0`); `rules/superweapon_type.rs`: die Art und SW_Firewall::LoadFromINI (`10071620`).
- `sim/ares_firestorm.rs`: die Häuser, deren Feuersturm im Gange ist (HouseClass+0x1FA, gespeichert und gehasht) und der Rahmen jedes Abschnitts (Building+0x61C, gespeichert und gehasht); SetFirestormState `10022590`, UpdateFirewall `10013280`, UpdateFirewallLinks `10013630`, IsActiveFirestormWall `10012770`, ImmolateVictim, FindFirstFirestorm (`10014DF0`, Hook `0x5880A0`), buildLines `100113D0`, der Platzierungsschatten (`0x006D59D0` unter Hooks `0x6D5455`/`0x6D5A5C`) und den Zonenstapel von SetFirestormState über die Zellen der Abschnitte.
- `sim/superweapon/firewall.rs`: Aktivieren Sie `100715C0`, Deaktivieren Sie `100715F0` über die Charge-Drain-Besitzer in `superweapon/fire.rs` und `superweapon/mod.rs`.
- Hook-Sites: Building Update `0x440378` (`techno_ai.rs`), Put `0x440D01` und Remove `0x445DF4` (`lifecycle.rs`), ReceiveDamage `0x4423E7` (`combat/world_receiver.rs`), CanSell `0x449518` (`production_sell.rs`), GetCurrentFrame `0x43EFB3` (`building_art.rs`), Foot Update `0x4DA53E` und Infanterie-KI `0x51BD4C` (`object_turn.rs`), Can_Enter_Cell `0x51C4C8` und `0x73F7B0` (`object_entry.rs`), Feuer `0x6FF008`/`0x6FF860` und der Inviso-Arm von `0x4688BD` (`combat/projectile_delivery.rs`), Bullet-Update `0x467B94` (`projectile.rs`, `world/projectile_collision.rs`), Place_Production `0x4FB257` und ExitObject `0x445355` (`production_placement.rs`, `ai_base_building.rs`), der Low-Power-Hook `0x4F8C97` (`house_eva.rs`, der auch jeden `BuildConst=`-Eintrag testet), Trigger-Aktionen 92/93 (`trigger_runtime_ares.rs`) und die Client-Gesundheitsleiste `0x6F64CB` (`app/presentation/ui_overlays.rs`).

## Nicht im Lieferumfang enthalten <a id="not-included"></a>

- Der Build-Arm von RecalcZoneType wird nur im Batch von SetFirestormState (`map::resolved_terrain::recalc_zone_type_with_buildings`, ab `Simulation::ares_firestorm_update_pathfinding`) ausgeführt. Die anderen Recalc-Autoren von VERA (eine Overlay-Änderung an der Zelle, die Änderung der Spielfeldgröße der Auslöseaktion 40) übernehmen die Geländeeingaben allein, und ein Abschnitt, der während des Feuersturms platziert oder entfernt wird, behält die Klasse seiner Zelle bis zum nächsten Umschalten bei, bei dem die Platzierung von Native Recalc den Arm sofort anwendet. Wirkung: Die Zonen verbinden sich über diesen einen Abschnitt bis zum nächsten Umschalten. Das Pfadgitter blockiert es in beide Richtungen. Häufigkeit: Bau eines Abschnitts während eines Feuersturms.
- Grabenlinien (`IsTrench`, die andere Hälfte von `IsLinkable`) sind durch denselben Linienaufbau und denselben Platzierungsschatten verbunden, und die Grabendurchquerung bewegt die Bewohner zwischen benachbarten Gräben ([ares-building-hooks.md](ares-building-hooks.md)).
- Das Netzwerkereignis `FirewallToggle` (`0x61`): Ares 3.0 verarbeitet es (Networking_RespondToEvent `1006A540`, ein SetFirestormState-Schalter), löst es jedoch nie aus (die DLL enthält keinen Raiser; der wiederhergestellte RaiseFirewallToggle hat keinen Aufrufer), sodass es dort auch durch keine Spieleraktion erzeugt wird.
- Der Low-Power-Drop und die erneute Überprüfung des Technologiebaums eines Click-Runs gelten nativ nur für das Haus des lokalen Spielers; VERA betreibt sie für jedes von Menschen kontrollierte Haus.
- Ein expliziter `FirestormWarhead=none` passiert nativ einen Nullsprengkopf; VERA lässt diesen Schaden fallen und zeigt weiterhin die Verbrennungsanimation.
