---
layout: default
title: "Optionales Phobos-Update für Schussanimationen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales Phobos-Update für Schussanimationen

Die Schussanimation `Anim=` einer Waffe entsteht beim Feuern an der Mündung
und wird an die feuernde Einheit gehängt. Im Originalspiel folgen ihr Animationstyp
und ihre Position der Einheit danach aber nicht: Eine sich drehende Einheit
behält den Blitz der ersten Richtung an der ersten Mündungsposition. Mit Phobos
kann die Schussanimation während der Wiedergabe der Blickrichtung und der
Mündung der feuernden Einheit folgen.

```ini
[AudioVisual]                       ; rulesmd.ini
FiringAnim.Update=yes               ; Standard für Waffen ohne eigenen Schlüssel

[WeaponType]                        ; rulesmd.ini oder die Typdaten der Karte
Anim.Update=no                      ; diese Waffe behält den ursprünglichen statischen Blitz
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[AudioVisual] FiringAnim.Update` | `no` | Standard für jede Waffe ohne eigenen Schlüssel |
| `[WeaponType] Anim.Update` | Wert aus `[AudioVisual]` | `yes` aktualisiert Typ und Position der Schussanimation in jedem Frame aus Blickrichtung und Mündung der feuernden Einheit |

Der eigene Wert einer Waffe gewinnt gegen den globalen; fehlt der Schlüssel,
erbt die Waffe den globalen. `[General] Phobos=no` hält das Originalverhalten,
auch wenn die Schlüssel `yes` verlangen. Verfolgt wird nur eine Waffe, die
tatsächlich eine Schussanimation `Anim=` abspielt.

Solange die Animation läuft, wählt eine Änderung der Blickrichtung der feuernden
Einheit die Animation der Waffe für die neue Richtung (dieselbe richtungsabhängige
Auswahl wie beim Mündungsblitz des Schusses), und eine Änderung von Blickrichtung
oder Mündungskoordinaten versetzt die Animation an die aktualisierte
Feuerkoordinate. Bei aktivem Verfolgen wird auch ein Gebäude als Eigentümer der
Animation gesetzt, sodass seine Schussblitze ihm ebenfalls folgen.

Dieser Effekt kann mit `Next=` kollidieren: `Next=` ändert den Animationstyp
im Lauf der Zeit, und dieses Merkmal setzt den Typ auf die richtungsabhängige
Schussanimation zurück, sodass die Animation möglicherweise nicht normal endet.
Speicherstände aus der Zeit vor diesem Merkmal laden ihre Animationen unverfolgt
(`AnimObject::firing_anim` fehlt und wird als `None` gelesen), sodass diese
Animationen den ursprünglichen statischen Blitz behalten.

Das Original-Schussende `TechnoClass::Fire_At @ 0x006FF394` prüft `WhatAmI`
bei `0x006FF42B` und ruft `SetOwnerObject @ 0x00424B50` nur für eine
Nicht-Gebäude-Einheit auf. Phobos patcht `0x6FF42B` (`Ext/Anim/Hooks.cpp:724-744`)
und kehrt nach `0x6FF437` zurück, sodass eine Schussanimation mit aktivem
`Anim.Update` markiert wird und auch ein Gebäude einen Eigentümer erhält.
`AnimClass_AI_Early` patcht `0x423B95` (Rücksprung `0x423BC8`) und ruft
`AnimExt::UpdateAsFiringAnim` (`Ext/Anim/Body.cpp:72-105`) auf; die Funktion
liest Blickrichtung und Rendering-Koordinaten des Eigentümers neu und
aktualisiert Typ und Position der Animation. VERA verfolgt dies in
`sim::anim_class::firing_anim::update_as_firing_anim`, bewaffnet
durch `damage_consequences::admit_muzzle_anim` über
`AnimObject::track_firing_anim` und ausgeführt in
`anim_class::ai::visit_anim` vor den normalen Animationsprüfungen. Für die
Blickrichtung des Eigentümers wird seine Rumpfausrichtung verwendet, für die
Rendering-Position sein gemeinsamer Mittelpunkt. Fehlt der Eigentümertyp in den
Regeln, folgt die Animation weiterhin der Blickrichtung und wechselt den Typ,
ihre Position bleibt jedoch unverändert.