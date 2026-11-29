---
layout: default
title: "Tiberianische Sonnenionenkanone"
lang: de
---

# Tiberianische Sonnenionenkanone <a id="tiberian-sun-ion-cannon"></a>

[English](../ts-ion-cannon.md) · [简体中文](../zh-CN/ts-ion-cannon.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Die GDI-Ionenkanone der Tiberian Sun feuerte einen Strahl aus dem Orbit auf eine Zelle. Yuri's Revenge behielt die Explosion bei, die die Auslöseaktion „Ionenkanonenschlag“ immer noch verwendet, ließ aber die Superwaffe fallen, sodass gamemd `Type=IonCannon` als unbekannten Namen liest. VERA fügt es wieder hinzu und liest es so, wie Firestorm 2.0 es liest. Retail RULESMD.INI enthält immer noch Tiberian Suns `[IonCannonSpecial]` mit `Type=IonCannon`, listet es aber nicht unter `[SuperWeaponTypes]` auf, und keine Retail-Karte tut dies, sodass Aktienspiele wie zuvor ablaufen.

```ini
; A mod's RULESMD.INI, or a map
[SuperWeaponTypes]
; ...the retail entries 1 to 12, then:
13=IonCannonSpecial

[IonCannonSpecial] ; retail RULESMD.INI has these keys; a map repeats them
Type=IonCannon
Action=IonCannon   ; the player aims it at a cell
RechargeTime=8.5   ; minutes
IsPowered=true

[MYUPLINK]         ; the building that grants it
SuperWeapon=IonCannonSpecial

; The blast reads keys Yuri's Revenge already has:
[General]
IonBlast=RING1     ; the ring (the last SplashList= anim on water)
IonBeam=IONBEAM
[CombatDamage]
IonCannonDamage=751
IonCannonWarhead=IonCannonWH
```

- Die Schlüssel eines Typs werden nur aus der Datei gelesen, die ihn auflistet, und aus den danach gelesenen Dateien, in der Befehl RULESMD, dem Modus INI, der Map. Die RULESMD.INI eines Mods, die `IonCannonSpecial` auflistet, erhält die Einzelhandelsschlüssel. Eine Karte, die es auflistet, muss `Type=IonCannon`, `Action=IonCannon` und den Rest selbst enthalten; Ohne sie hat der Typ kein `Type=` und sein Cameo macht nichts.
- Der Spieler klickt auf das Cameo und dann auf eine Zelle. Die Explosion landet in der Mitte dieser Zelle, auf der Höhe ihres Niveaus; ein Hang erhöht es nicht. Es ist die gleiche Explosion wie bei der Auslöseaktion: der Ring und der Strahl, `IonCannonDamage=` mit `IonCannonWarhead=` (zuerst auf einem Brückendeck, dann auf dem Boden), ein Blitz und die Welle, die in der Nähe befindliche Einheiten 79 Frames lang erschüttert.
- Verwenden Sie `Action=IonCannon`. Ohne Ares feuert ein Klick die erste Superwaffe ab, deren `Action=` übereinstimmt, sodass eine Aktion, die eine andere Superwaffe verwendet (z. B. `Nuke`), stattdessen diese abfeuert; Ein Ares-Spiel feuert den bewaffneten Typ ab. Ohne eine Zielaktion wird der Cameo-Auftritt sofort bei Zelle 0,0 ausgelöst.
- Beim Abfeuern gibt es keinen Ton und keine EVA-Zeile ab, wie in Firestorm.
- Auch Computerspieler feuern damit auf ein feindliches Objekt. Ein Objekt, das durch die Explosion getötet werden kann (seine Stärke beträgt nicht mehr als `IonCannonDamage=`), ist den Eintrag seiner Art mit `[General] AIIonCannon*Value=` wert, ebenso wie die Atombombe; Alle anderen sind 1 oder 3 für ein Gebäude wert. Ein getarntes Objekt erhält einen zufälligen Wert. Im Gegensatz zur Wahl der Atombombe zielt sie auch auf Objekte jenseits des sichtbaren Randes der Karte, ignoriert die durch den Auslöser gesetzte Zielzelle, zählt eine Kriegsfabrik, die Schiffe baut, gibt keinen Tech-Center-Wert an und zählt ein MCV nur, wenn es im ersten `[AI] BuildConst=` Eintrag eingesetzt wird.
- Ares hat keinen Typus dieses Namens. In einem Ares-Spiel wird es auf die gleiche Weise abgefeuert, und die Zieltasten von Ares (`SW.AITargeting=` und dergleichen) gelten nicht für es.

Firestorm 2.0-Beweis: Die Namenstabelle `0x0070FED4` (IonCannon ist ihr Index 3) und `SuperWeaponTypeClass::Read_INI`s `Type=` lauten `0x0060D215`; sein `Action=` liest `0x0060D1F6` durch ReadAction `0x0044AB90` (Aktionstabelle `0x006CCC70`, IonCannon ist Aktion 37); `SuperClass::Discharge` `0x0060B730` und `SuperClass::Place` `0x0060BDC0` Fall 3 (`0x0060BE21..0x0060BEC6`), der den IonBlast (`0x004EDB90`) aufbaut; Der Superloop der Haus-KI `0x004C9E20` Fall 3 und sein Zielwähler `0x004C9F30`. Code: `sim::superweapon::ion_cannon`, `ai_fire::ion_cannon_target` und der Eigentümer der Explosion, `sim::world::ion_blast`.

Rückstände: Es zielt mit dem Angriffscursor, da Yuri's Revenge keinen Ionenkanonen-Cursor hat. Wie jede Superwaffe, die über die Zwölf hinausgeht, kann sie nicht auf dem Radar gezielt werden. Die Superwaffen-Sprachtasten von Firestorm (`RechargeVoice=` und dergleichen) benennen die Sprache der Tiberian Sun und werden nicht vorgelesen, sodass in keiner Zeile angegeben wird, dass sie bereit ist. Der Knaller ist Gamemds; Die eigene Explosion von Firestorm wurde nicht verglichen. Der Computer feuert durch den Start von gamemd und nicht durch die direkte Entladung von Firestorm, sodass Computerspieler auch benachrichtigt werden, wenn der Typ `AIDefendAgainst=` setzt. Die Aktualisierung der Seitenleiste von Firestorm nach dem Start wird nicht portiert.
