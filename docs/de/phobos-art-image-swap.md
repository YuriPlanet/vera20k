---
layout: default
title: "Optionaler Phobos-Bildtausch"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionaler Phobos-Bildtausch

VERA20K portiert Phobos' `[General] ArtImageSwap=`. Jeder Build enthält es, und
der Laufzeit-Schalter von Phobos entscheidet, ob es wirkt. Der Schlüssel selbst
schaltet Phobos ein, sofern nicht `[General] Phobos=no` gesetzt ist oder der
Phobos-Schalter des Startprogramms auf Off steht. Wenn es wirkt, benennt das
`Image=` der eigenen ART-Sektion eines TechnoTyps seine SHP- oder VXL-Dateien
für alle TechnoTypen, nicht mehr nur für Animationen und Gebäude.

```ini
[General]                     ; rulesmd.ini
ArtImageSwap=false            ; boolean, Standard false
```

Bei ausgeschaltetem Schlüssel bleiben die Retail-Lesewege: art `Image=` gilt
für Animationen und Gebäude, und Infanterie, Einheiten und Flugzeuge behalten
das Bild, das ihr Rules-`Image=` oder ihre Typ-ID auswählt. Bei eingeschaltetem
Schlüssel liefert die eigene ART-Sektion den visuellen Dateinamen:

| Typ | Visuelle Datei |
| --- | --- |
| Infanterie | der art-`Image=`-Name mit `.SHP` |
| Einheit, `Voxel=no` | der art-`Image=`-Name mit `.SHP` |
| Einheit, `Voxel=yes` | der art-`Image=`-Name mit `.VXL` |
| Flugzeug, `Voxel=yes` | der art-`Image=`-Name mit `.VXL` |
| Flugzeug, `Voxel=no` | unverändert; `ReplaceImageAircraft` tauscht nur Voxel-Flugzeuge |
| Gebäude | der Retail-art-`Image=`-Leseweg; diese Funktion fügt keinen zweiten Gebäudeweg hinzu |

`Image=` enthält nur den Dateinamen ohne `.SHP`- oder `.VXL`-Endung. Es ersetzt
nur den visuellen Namen. Die übrigen Tags der eigenen Sektion bestimmen weiter
Flags, Palette, Cameo und Türme; ist der Name zugleich eine ART-Sektion, wird
kein Tag aus dieser Sektion gelesen. Phobos liest den Wert in einen
`char[25]`-Puffer, daher behält VERA20K höchstens 24 Zeichen.

## Native Hooks

Phobos hakt sowohl `ReadINI` als auch `Load` der betroffenen Typklassen:

| Typ | `ReadINI` | `Load` |
| --- | --- | --- |
| Infanterie | `0x524734` | `0x524B53` |
| Einheit | `0x747B49` | `0x74809E` |
| Flugzeug | `0x41CD54` | `0x41CE7E` |

`ReplaceImageInfantry` erzeugt immer eine `name.SHP`-Referenz.
`ReplaceImageUnit` erzeugt bei `Voxel=no` `name.SHP` und ersetzt bei
`Voxel=yes` vorübergehend `ImageFile` durch `name` und ruft `LoadVoxel` auf.
`ReplaceImageAircraft` führt den Voxel-Tausch nur bei `Voxel=yes` aus. Phobos
liest den Schlüssel einmal aus `RULESMD.INI` (`Phobos.INI.cpp:275`) in
`Phobos::Config::ArtImageSwap`, dessen Konstruktorstandard false ist
(`Phobos.INI.cpp:49`).

## Warnungen zu Retail-Art

Vor dem Einschalten müssen diese Retail-Platzhalter entfernt oder umgeschrieben
werden:

```ini
[CAML]
Image=JOSH

[BFRT]
Image=SREF
```

Beide sind Nicht-Gebäude-TechnoSektionen, die über art `Image=` das Bild eines
anderen Typs ausleihen. Mit der Funktion wird der Platzhalter zu einem echten
Ersatznamen; der Typ lädt dann `JOSH.SHP` oder `SREF.SHP` statt seines
vorgesehenen Bildes.

`[CLNT]` hat kein eigenes Bild. Retail-art enthielt einst `Image=ARND` als
Platzhalter, das ohne diese Funktion wirkungslos blieb. Die Rules-Sektion trägt
jetzt `Image=CIVC`, daher stammt der visuelle Name nicht mehr aus dem alten
`[CLNT]`-art-Platzhalter. `[UTNK]` und ähnliche Sektionen wählen ihr Bild
ebenfalls über `rulesmd.ini` (`[UTNK] Image=HTNK`). `ArtImageSwap=true` macht
diese Sektionen nicht von sich aus konfliktär, aber ein altes art-`Image=`
muss entfernt oder umgeschrieben werden, bevor es anfängt, eine Datei zu
benennen.

## Zuständigkeit in VERA20K

- `rules/native_processing/pass_processor.rs`: Jede erreichte Regelschicht
  liest `ArtImageSwap` über `phobos_read`, sodass der Schlüssel allein das Spiel
  als Phobos markiert. Eine spätere Schicht ohne den Schlüssel behält den
  früheren Wert. Das Lesen liegt vor den Typregistern, wie beim skalaren
  Rules-Lesen.
- `rules/ruleset/general.rs`: `GeneralRules::art_image_swap`, Standard false,
  aus dem zurückbehaltenen Skalar veröffentlicht und in der Regelübersicht
  enthalten.
- `rules/native_processing/pass_techno.rs`: Nachdem
  `ObjectTypeClass::ReadINI` die eigene ART-Sektion gelesen hat, ruft
  `apply_phobos_art_image_swap` bei eingeschaltetem Schlüssel und Phobos-Schalter
  auf. Infanterie und Einheiten gelten immer; Flugzeuge nur mit `Voxel=yes`;
  Gebäude behalten den Retail-art-`Image=`-Leseweg.
- `rules/object_image.rs`: `ObjectImageState::image_swap` ist der getrennte
  visuelle Name. `apply_phobos_art_image_swap` liest nur `Image=` aus der
  eigenen ART-Sektion, `visual_image` speist die SHP-Anforderung
  (`load_plain_shp`) und das Voxel-Laden (`load_voxel`), und die eigenen
  `Voxel=`-, `Turret=`-, `Cameo=`- und Palettenlesewege bleiben unberührt.
  Ändert eine spätere Rules-Schicht das Rules-`Image=`, löscht `read_input` den
  Tausch.
- `rules/voxel_frame_catalog.rs`: `voxel_image_id` und
  `object_voxel_image_id` folgen dem Tausch nur bei
  `rules.phobos() && rules.general.art_image_swap`, sodass Zeichnung und
  Modellplan denselben VXL-Namen verwenden wie `load_voxel`.
- `rules/ruleset/config_hash.rs`: Die Einstellung geht in den
  Konfigurationshash ein; ein Mehrspielerraum kann keine Spiele mit
  unterschiedlichen Antworten mischen.
- `sim/snapshot/migration.rs`: Alte Spielstände behalten ihren alten
  `ObjectImageState` über die `image_swap`-Füllung; ein Spielstand mit dem Feld
  wird normal wiederhergestellt.
- Tests: `rules_in_core/native_processing_tests.rs` deckt Infanterie-SHP,
  Einheiten-SHP, Voxel-Flugzeuge und Nicht-Voxel-Flugzeuge ab;
  `rules/object_image.rs` den reinen visuellen Namen;
  `render/unit_atlas_tests.rs` den VXL-Namen der Einheit;
  `rules/extension_switch_tests.rs` den Phobos-Schalter und den Off-Fall.

## Unterschied zu Phobos

Phobos liest `ArtImageSwap` einmal aus `RULESMD.INI`. VERA20K liest jede
erreichte Regelschicht und danach Modus- und Kartenschichten, daher kann ein
nur in einer späteren Schicht gesetzter Schlüssel das Bild ändern, wo Phobos
die frühere Antwort behielte. Das folgt dem geschichteten Regelmodell von
VERA20K.

## Implementierung und Geltungsbereich

VERA20K hält das Rules-`Image=` und den visuellen Tausch in zwei Feldern,
statt `ImageFile` um `LoadVoxel` herum vorübergehend zu überschreiben. Bild,
Flags und Spielstandsidentität stimmen überein; Code, der das zurückbehaltene
Rules-Bild liest, sieht weiterhin das eigene Bild des Typs.

Ein Nicht-Voxel-Flugzeug behält sein Rules-Bild, passend zu
`ReplaceImageAircraft`. Das ist beabsichtigt, auch wenn Infanterie oder eine
Einheit einen SHP-Tausch verwenden dürfen.

Werte über 24 Zeichen werden abgeschnitten, wie beim nativen `char[25]`-Lesen.
