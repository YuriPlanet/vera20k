---
layout: default
title: "Benutzerdefinierte Phobos-Insignien"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Benutzerdefinierte Phobos-Insignien

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieses Phobos-Merkmal ist in jedem Build enthalten. Es ersetzt den ursprünglichen Rangblock, wenn Phobos im Spiel läuft; die Regeln wirken nur über die Phobos-Daten des Spiels ([Phobos](phobos.md#the-phobos-switch)). Ohne Phobos bleibt die Ares-Insignie (wenn Ares spielt) oder die ursprüngliche PIPS-Rangzeichnung erhalten. Die Ares-Insignienschlüssel der Typen werden in beiden Regelschreibweisen gelesen, sodass der Rang-Zweig von Ares auch ohne `ares.mix` die eigenen SHP zeichnet, wenn andere Schlüssel Ares einschalten; ein Spiel mit ausgeschaltetem Ares behält den ursprünglichen Rang-Zweig. Bei beiden Erweiterungen gewinnt Phobos.

Die native Identität ist Phobos `TechnoExt::DrawInsignia` (`src/Ext/Techno/Body.Visuals.cpp`) hinter `TechnoClass_DrawExtras_Insignia @ 0x6F534E`; der Hook überspringt den ursprünglichen Rang-Zweig bei `0x6F5388` und ruft `DrawInsignia` auf. Der Typkatalog ist Phobos `InsigniaTypeClass` (`src/New/Type/InsigniaTypeClass.cpp`).

## Globale Sichtbarkeit und Position

```ini
[General]
EnemyInsignia=yes                 ; Standard ja; mit Ares geteilt
DisguiseBlinkingVisibility=owner  ; Standard owner; kommagetrennte AffectedHouse-Flags

[AudioVisual]
DrawInsignia.OnlyOnSelected=no    ; Standard nein
DrawInsignia.UsePixelSelectionBracketDelta=no ; Standard nein
DrawInsignia.AdjustPos.Infantry=5,2            ; Standard 5,2
DrawInsignia.AdjustPos.Units=10,6             ; Standard 10,6
DrawInsignia.AdjustPos.Buildings=10,6         ; Standard 10,6
DrawInsignia.AdjustPos.BuildingsAnchor=       ; ungesetzt: keine Verankerung; top|lefttop|leftbottom|bottom|rightbottom|righttop
```

`EnemyInsignia` ist der Standard für `Insignia.ShowEnemy` eines Typs: Der Rang eines Gegners wird gezeichnet, wenn der Betrachter mit dem Besitzer verbündet ist, das Beobachterhaus ist oder der wirksame `ShowEnemy`-Wert wahr ist. Ein getarnter Techno folgt dem getragenen Typ und Haus, solange der Beobachter die Tarnung nicht durchschaut.

`DisguiseBlinkingVisibility` ist ein `AffectedHouse`-Publikum (`owner`, `allies`, `enemies`, `neutral`, `team`, `others`, `all`, `none` oder eine kommagetrennte Kombination), das durch das Blinken einer getarnten Einheit sieht. Der native Aufruf lautet `CanTargetHouse(flags, owner, current player)`: Der echte Besitzer des getarnten Objekts ist die Quelle, der aktuelle Spieler das Ziel, nicht umgekehrt. Ein Beobachterhaus sieht immer durch. Ein Länder-/HouseType-Abschnitt kann den globalen Wert überschreiben:

```ini
[Americans]
DisguiseBlinkingVisibility=neutral
```

In dieser Überschreibung bedeutet `none` kein Publikum, während `<default>` sie löscht und ungültiger Text den vorherigen Wert behält.

`OnlyOnSelected=yes` blendet jede Insignie außer bei ausgewählten oder mit der Maus überfahrenen Objekten aus. Der ursprüngliche Block wird bei aktivem Phobos trotzdem übersprungen.

Die Versätze sind Bildschirmpixel, die nach der Rangposition des Objekts addiert werden. Ein Gebäude mit `BuildingsAnchor=` wird vom Ankerpunkt des Gebäudeauswahlrahmens aus platziert, bevor der Gebäudeversatz addiert wird; ohne ihn wird der Versatz an der Objektposition addiert. `UsePixelSelectionBracketDelta` addiert das `PixelSelectionBracketDelta` des Typs zur vertikalen Position jeder Kategorie.

## Schlüssel pro TechnoType

```ini
[TechnoType]
Insignia=                         ; Basis-SHP für alle Ränge
Insignia.Rookie=                  ; ein Rang; überschreibt das Basisbild
Insignia.Veteran=
Insignia.Elite=
InsigniaFrame=-1                  ; Basisframe, -1 behält den Standard
InsigniaFrame.Rookie=-1
InsigniaFrame.Veteran=-1
InsigniaFrame.Elite=-1
InsigniaFrames=-1,-1,-1           ; Kurzform für Rekrut,Veteran,Elite; Einzelframes gewinnen
Insignia.ShowEnemy=               ; ungesetzt behält; none/<none>/<default> erbt EnemyInsignia; yes/no setzt den Wert
```

Die Namen sind SHP-Dateinamen ohne `.shp`; VERA hängt die Endung an, wenn sie fehlt. Die gemeinsamen Schlüssel `Insignia` und `InsigniaFrame` gelten für alle drei Ränge, die rangbezogenen Schlüssel überschreiben ihren eigenen Rang. Dieselbe Namenshistorie und dieselben Frame-Regeln gelten in jedem erreichten Rules-Durchlauf: Spätere Namen werden an die erhaltene Liste angehängt, und eine Datei, die nicht geladen werden kann, lässt die früher geladene Datei in Gebrauch. `InsigniaFrames` ist eine Drei-Werte-Kurzform; ein ausdrücklicher `InsigniaFrame`-Wert ungleich -1 gewinnt gegen den entsprechenden Kurzformwert.

`Insignia.ShowEnemy` ist mit Ares geteilt. Wenn Phobos zeichnet, gelten Phobos' `Nullable<bool>`-Regeln: Ein fehlender Schlüssel behält den vorherigen Wert (anfangs gibt es keine Überschreibung, also entscheidet `[General] EnemyInsignia`); `none`, `<none>` oder `<default>` löscht die Überschreibung; `yes` und `no` setzen sie. Der Ares-Pfad behält ohne Phobos die eigenen Nullable-Regeln von Ares (`none` bedeutet falsch, `<none>` wird abgelehnt). Die Basisschlüssel `Insignia` und `InsigniaFrame` werden ohne Phobos ebenfalls auf Ares-Art gelesen; die Phobos-eigenen Schlüssel sind `InsigniaFrames`, `InsigniaType*` und die `DrawInsignia.*`-Globalen.

## Turm- und Passagiervarianten

```ini
[TechnoType]
Gunner=yes                        ; der Waffenblock existiert nur für Gunner-Typen
WeaponCount=2

Insignia.Weapon1=                 ; N ist 1-basiert, wie in Phobos
Insignia.Weapon1.Rookie=
Insignia.Weapon1.Veteran=
Insignia.Weapon1.Elite=
InsigniaFrame.Weapon1=-1
InsigniaFrame.Weapon1.Rookie=-1
InsigniaFrame.Weapon1.Veteran=-1
InsigniaFrame.Weapon1.Elite=-1
InsigniaFrames.Weapon1=-1,-1,-1

Insignia.Passengers0=             ; N ist die Passagierzahl, 0..Passengers
Insignia.Passengers0.Rookie=
Insignia.Passengers0.Veteran=
Insignia.Passengers0.Elite=
InsigniaFrame.Passengers0=-1
InsigniaFrames.Passengers0=-1,-1,-1
```

Die Turmvariante wird über die aktuelle Waffennummer des Objekts gewählt. Die Passagiervariante wird über die mitgeführte Anzahl gewählt, oder über die gesamte Frachtgröße bei `Passengers.BySize=yes` (Standard ja), begrenzt auf `Passengers=`. Eine Waffenvariante wird nach einer Passagiervariante zusammengeführt, daher gewinnen ihre Form und ihr Frame, wenn beide gesetzt sind.

Die Indexregeln folgen der Phobos-Quelle: `InsigniaType.WeaponN`, `Insignia.WeaponN`, `InsigniaFrame.WeaponN` und `InsigniaFrames.WeaponN` verwenden 1-basierte Waffennummern, während die `PassengersN`-Familie die 0-basierte Passagierzahl verwendet. Die Quelle bildet die Waffenschlüssel mit `idx + 1`; ältere Texte, die den Typ-Schlüssel als 0-basiert beschreiben, meinen denselben Slot mit einer anderen Nummerierung. Die direkten Schlüssel behalten ihre Werte über Rules-Durchläufe; eine Variante ohne eigenen Schlüssel erbt die Basisvariante.

## Typkatalog und `InsigniaType`

Ein Typkatalog wird in den Regeln registriert; jeder Eintrag ist ein normaler Abschnitt:

```ini
[InsigniaTypes]
0=SOMEINSIGNIATYPE
1=OTHERINSIGNIATYPE

[SOMEINSIGNIATYPE]
Insignia=PIPS
Insignia.Rookie=
Insignia.Veteran=
Insignia.Elite=
InsigniaFrame=-1
InsigniaFrame.Rookie=-1
InsigniaFrame.Veteran=-1
InsigniaFrame.Elite=-1
```

Ein TechnoType wendet den ganzen Eintrag mit `InsigniaType=` an, oder pro Variante mit `InsigniaType.WeaponN=` / `InsigniaType.PassengersN=`:

```ini
[TechnoType]
InsigniaType=SOMEINSIGNIATYPE
InsigniaType.Weapon1=SOMEINSIGNIATYPE
InsigniaType.Passengers0=OTHERINSIGNIATYPE
```

Ein aktiver Typ liefert Form und Frame für die Variante; sein Eintrag hat keinen Frame-Vektor. Die direkten `Insignia*`-Schlüssel dieser Variante werden gespeichert, aber für die Zeichnung ignoriert, solange der Typ aktiv bleibt. Ein unbekannter Name lässt den aktiven Zeiger unverändert. Ist kein Typ aktiv, zeichnen die direkten Schlüssel; ist einer aktiv, macht ein unbekannter Name die direkten Schlüssel nicht sichtbar. Der Zeiger bleibt über Rules-Durchläufe erhalten: Ein späterer Durchlauf ohne den Schlüssel behält den früheren Typ, und der aktuelle Eintrag wird erneut aus dem Katalog gelesen. Ein leerer Wert, `none` oder `<none>` löscht den Zeiger; danach zeichnen die gespeicherten direkten Schlüssel wieder. Ein tatsächlich `none` benannter Eintrag wird zuerst aufgelöst und bleibt ein gültiger Name. `none`/`<none>` sind aus einer normalen INI erreichbar; ein Leerwert-Reset benötigt weiterhin einen synthetischen oder In-Memory-Eintrag, weil VERAs frischer INI-Leser leere Werte verwirft.

Der Typeintrag liest nur `Insignia=` und `InsigniaFrame=` (mit ihren Rangschlüsseln); er liest keine `InsigniaFrames`, Paletten oder Turm-/Passagiervarianten. `DisguiseBlinkingVisibility` ist kein Typ-Schlüssel; es ist eine globale `[General]`-Einstellung mit einer Länder-/HouseType-Überschreibung.

## Form- und Frame-Auswahl

Die Zeichnung löst zuerst die Basisvariante, dann eine Passagiervariante, dann eine Waffenvariante auf. Jede Zuweisung ersetzt die vorherige Form nur, wenn ihr SHP-Zeiger nicht null ist; eine Variante ohne Form behält die vorherige Form. Die neueste erfolgreich geladene Datei der gewählten Ebene gewinnt, sodass ein fehlgeschlagener späterer Ladevorgang auf die frühere Datei und nicht auf die ursprüngliche Grafik zurückfällt.

Ohne benutzerdefinierte Form wird das ursprüngliche `PIPS.SHP` verwendet. Eine benutzerdefinierte Form verwendet standardmäßig Frame 0, wenn kein Frame gesetzt ist; eine ursprüngliche PIPS-Form verwendet die ursprünglichen Standardwerte (Veteran 14, Elite 15, Rekrut nichts). Der endgültige Frame ist der einzelne `InsigniaFrame` der Variante, wenn er nicht -1 ist, sonst ihr `InsigniaFrames`-Eintrag für den Rang, sonst der Standard. Dieselbe Rangfolge gilt für Katalogeinträge. Die Wahl benutzerdefiniert/ursprünglich erfolgt anhand der aufgelösten Form; eine fehlende benutzerdefinierte Datei fällt daher ebenfalls auf ursprüngliche Frames zurück.

## Testszenario

`tests/maps/phobos-custom-insignia.map` ist eine interaktive Szene, abgeleitet aus der Placement-Preview-Karte. Sie enthält drei MTNKs und drei GIs des Spielers als Rekrut, Veteran und Elite, zwei Variantentransporter des Spielers (`FV` mit `InsigniaType.Weapon1=`, `HTK` mit `InsigniaType.Passengers0=`), ein `GAPOWR` des Spielers und zwei sowjetische Panzer; Layout und erwartetes Ergebnis stehen in `tests/maps/phobos-custom-insignia.md`.

## Zuständigkeit in VERA20K

- `rules/insignia_type.rs` — der `[InsigniaTypes]`-Katalog, die Variantenakkumulation pro Typ, die Typauflösung und die `DrawInsignia.*`-Globalen.
- `rules/ruleset.rs` — die Länder-/HouseType-Überschreibung von `DisguiseBlinkingVisibility`; `rules/ruleset/country_side.rs` stellt die Abfrage bereit.
- `rules/object_type.rs` — der Phobos-Insignienblock pro Typ und `Passengers.BySize`.
- `rules/native_processing/pass_references.rs` — Kataloglesungen in jedem Rules-Durchlauf vor den Typkörpern.
- `rules/native_processing/pass_techno.rs` — Insignienlesungen pro Durchlauf mit dem Katalogstand desselben Durchlaufs.
- `app/presentation/ui_overlays.rs` — Sichtbarkeit, Typ-/Waffen-/Passagierauswahl, Form-/Frame-Auflösung, Versätze und der endgültige Rangstreifen.
- `render/selection_overlay.rs` — Laden der Katalog-/Typ-SHPs und der ursprüngliche PIPS-Rückfall.

## Restpunkte

- Phobos `InsigniaPalette*` (Basis-, Rang-, Waffen- und Passagierpaletten) ist nicht portiert. VERA zeichnet die aufgelöste Form über die Palette des normalen Rangstreifens.
- `Passengers.BySize` wird nur aus dem Basisabschnitt des Typs gelesen; eine Szenario- oder spätere Überschreibung wird nicht projiziert.
- Der Passagiervariantenvektor ist auf 1024 Einträge begrenzt; Phobos liest einen Eintrag pro `Passengers + 1` ohne Obergrenze.
- Der `InsigniaType`-Zeiger eines Typs behält direkte Schlüssel gespeichert, ignoriert sie aber, solange der Typ aktiv ist; ein Leerwert-Reset benötigt einen In-Memory-Schlüssel, weil VERAs frischer INI-Parser leere Werte verwirft. `none`/`<none>` setzen einen aus einer normalen INI geladenen Zeiger zurück.
- Die Länder-/HouseType-Überschreibung von `DisguiseBlinkingVisibility` gilt für das Blink-Gate der benutzerdefinierten Insignien; der ältere feature-gated Disguise-Owner-Helfer wird von diesem Merkmal nicht geändert.
- Noch kein nativer visueller Vergleich verankert die genaue Bildschirmposition, Palette oder den SHP-Frame; die Testkarte ist eine interaktive Rauchszene, kein Pixel-Orakel.
