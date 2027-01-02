---
layout: default
title: "Optionale benutzerdefinierte Phobos-Pip-Größen und -Frames"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale benutzerdefinierte Phobos-Pip-Größen und -Frames

Dieses Phobos-Feature ist in jedem Build enthalten. Jeder Schlüssel unten ist ein
Phobos-Read und öffnet den Phobos-Schalter des Spiels. Bei ausgeschaltetem
Schalter behält jede Zeile die gamemd-Frames aus `pips.shp`/`pips2.shp` und den
Schritt `(4,0)` für Einheiten bzw. `(4,2)` für Gebäude. Eingeschaltet ersetzen
die Schlüssel Größe, Versatz und Frame der generischen, Munitions-, Spawn- und
Tiberium-Zeilen.

```ini
[AudioVisual]                              ; rulesmd.ini
Pips.Generic.Size=4,0                      ; Schritt für Einheiten, Standard 4,0
Pips.Generic.Buildings.Size=4,2            ; Schritt für Gebäude, Standard 4,2
Pips.Ammo.Size=4,0                         ; Munitionsschritt Einheiten, 4,0
Pips.Ammo.Buildings.Size=4,2               ; Munitionsschritt Gebäude, 4,2
Pips.Tiberiums.EmptyFrame=0                ; PIPS-Frame, Standard 0
Pips.Tiberiums.Frames=                     ; Frames je Tiberium-Typ, leere Liste
Pips.Tiberiums.DisplayOrder=               ; Typreihenfolge, leer -> 0,2,3,1
Pips.Tiberiums.WeedEmptyFrame=0            ; PIPS-Frame, Standard 0
Pips.Tiberiums.WeedFrame=1                 ; PIPS-Frame, Standard 1

[SOMETECHNO]                               ; TechnoType
AmmoPipFrame=13                            ; PIPS2-Frame, Standard 13
EmptyAmmoPipFrame=-1                       ; PIPS2-Frame, -1 zeichnet keinen leeren Slot
AmmoPipWrapStartFrame=14                   ; PIPS2-Frame, Standard 14
AmmoPipSize=                               ; optionales X,Y; globaler Munitionsschritt
AmmoPipOffset=0,0                          ; Pixel, Standard 0,0
ShowSpawnsPips=yes                         ; Boolean, Standard yes
SpawnsPipFrame=1                           ; PIPS-Frame, Standard 1
EmptySpawnsPipFrame=0                      ; PIPS-Frame, Standard 0
SpawnsPipSize=                             ; optionales X,Y; globaler generischer Schritt
SpawnsPipOffset=0,0                        ; Pixel, Standard 0,0
```

## Größen und Versätze

`Pips.Generic.Size` ersetzt den Schritt zwischen aufeinanderfolgenden generischen
Pips, `Pips.Generic.Buildings.Size` denselben Schritt für Gebäude. Den
generischen Schritt teilen sich Besatzungs-, Passagier-, Passagier-Absorber-,
Mind-Control-, Tiberium- und Spawn-Zeilen; eine Spawn-Zeile nutzt zuerst ihr
eigenes `SpawnsPipSize` und fällt sonst auf die passende generische Größe zurück.
`Pips.Ammo.Size` und `Pips.Ammo.Buildings.Size` gelten nur für eine Zeile mit
`PipScale=Ammo`; `AmmoPipSize` eines TechnoTyps überschreibt sie und nutzt die
globale Gebäude- oder Einheitengröße als Rückfall. `SpawnsPipSize` überschreibt
nur die Spawn-Zeile und erbt die generische Größe.

Die X- und Y-Komponenten sind der horizontale und vertikale Vorschub nach jedem
Pip. `AmmoPipOffset` und `SpawnsPipOffset` verschieben nur den ersten Pip ihrer
eigenen Zeile, in Pixeln. Gebäude oder Einheit ergibt sich aus der Klasse des
Objekts, nicht aus den Foundation-Maßen. Klassenanker und Zeilenlift bleiben die
Originalwerte: Fahrzeug `(-15,10)`, Infanterie `(-4,10)`, Gebäude `(6,-1)`, die
Munitionszeile drei Pixel über ihrem normalen Anker.

Die originale `PipScale=Ammo`-Zeile nutzt PIPS2-Frame 13, in einer RA2-Installation
ohne den in YR eingefügten Frame dagegen Frame 12. Ein benutzerdefiniertes
`AmmoPipFrame` wird in beiden Installationen genau wie geschrieben verwendet.

## Munitions-Frames und `PipWrap`

Bei `PipWrap=0` oder negativ zeichnet die Zeile bis zu `GetPipMax` Slots. Gefüllte
Slots nutzen `AmmoPipFrame`; ab dem ersten leeren Slot malt ein nichtnegatives
`EmptyAmmoPipFrame` den Rest, der Original-Sentinel `-1` beendet die Zeile. Ein
benutzerdefinierter leerer Frame zeichnet somit die Kontur eines leeren Magazins.

Bei `PipWrap>0` zeichnet die Zeile genau `PipWrap` Slots statt `GetPipMax`. Die
Anzahl der Ebenen ist `GetPipMax / PipWrap - 1`; jeder Slot beginnt bei
`AmmoPipWrapStartFrame` und geht pro leerer Ebene einen Frame zurück. Ein volles
Magazin nimmt die höchste Ebene (`start + levels + 1`); ein leeres Magazin oder
eines unterhalb der ersten Ebene behält den Startframe. Ist `PipWrap` größer als
`GetPipMax`, gibt es keine Ebenen und jeder Slot zeichnet den Startframe.

## Tiberium- und Weed-Frames

Ein Objekt mit `PipScale=Tiberium`, das kein Weeder ist, zählt jeden
Tiberium-Typ getrennt: `amount / Storage * GetPipMax`, kaufmännisch gerundet,
wie die originale Menge je Typ. Die Slots werden dann in der Reihenfolge von
`Pips.Tiberiums.DisplayOrder` gefüllt: Jeder Slot nimmt einen verbleibenden Pip
des ersten Typs der Reihenfolge, der noch einen hat, sonst
`Pips.Tiberiums.EmptyFrame`. Die Reihenfolge entfernt doppelte und ungültige
Indizes und hängt jeden fehlenden Typ in Registrierungsreihenfolge an. Eine leere
Reihenfolge bedeutet `0,2,3,1`.

`Pips.Tiberiums.Frames` wird nach Tiberium-Typ indexiert. Ein Typ jenseits der
Liste oder ein negativer Eintrag fällt auf Frame 5 für Typ 1 und Frame 2 für alle
anderen Typen zurück; eine leere Liste zeichnet damit den Original-Satz
`2,5,2,2` für die vier Retail-Typen. Ein Mod mit mehr Typen erhält für jeden
zusätzlichen Typ Frame 2. Phobos selbst indexiert auch bei einem ungültigen Wert
den SHP und stürzt ab; VERA nutzt stattdessen den Rückfall, weil externe Daten
das Spiel nicht anhalten dürfen.

Eine `Weeder=yes`-Einheit oder ein `Weeder=yes`-Gebäude wechselt zwischen
`Pips.Tiberiums.WeedFrame` für gefüllte Slots und
`Pips.Tiberiums.WeedEmptyFrame` für den Rest. Eine Einheit nutzt ihren eigenen
Tiberium-Speicher; ein Gebäude liest den Unkrautspeicher `+0x314` des Hauses:
`GetWeedStoragePercentage` teilt dessen Gesamtmenge durch `[General]
WeedCapacity=`, Phobos multipliziert mit `GetPipMax` und addiert 0,5. Die
Gebäudezeile hängt an Ares' erneuter Freigabe des Building-Tiberium-Zweigs über
`0x00709B4E`; ein Refinery/ResourceDestination mit `Storage=` braucht außerdem
`Refinery.UseStorage=`. Ohne Ares hält der Bestand `0x00709B61` jede
Building-Tiberium-Zeile verborgen. VERA bildet den Speicher in
`sim/economy.rs` ab; der `Weeder=`-Entladepfad füllt ihn über `GiveWeed` und
zahlt kein Bargeld. Retail hat kein `Weeder=yes`-Gebäude; nur benutzerdefinierte
Daten erreichen diese Zeile.

## Kompatibilitätshinweise

- Ein negativer oder ungültiger Frame wird übersprungen oder durch den
  dokumentierten Rückfall ersetzt, statt den Phobos-Out-of-bounds-SHP-Index und
  einen IE zu reproduzieren.
- Die Zeilenlänge kommt weiterhin aus dem originalen `GetPipMax` und dem
  `PIP_ROW_LIMIT` der Anzeige; benutzerdefinierte Daten können keine unbegrenzte
  HUD-Zeile erzeugen.

Die Schlüssel werden mit den übrigen Regeln aufbewahrt und wandern über Speicher-
stände. Der Schalter gehört zu diesem aufbewahrten Zustand: Ein mit Phobos
ausgeschaltetes Spiel behält die Original-Frames, ein eingeschaltetes die
benutzerdefinierten.
