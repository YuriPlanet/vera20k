---
layout: default
title: "Optionaler Phobos-Auftritt fehlt"
lang: de
---

# Optionaler Phobos-Auftritt fehlt

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Ein Build mit `--features phobos` ist nötig, um den Platzhalter zu ersetzen, den die Seitenleiste für einen Typ anzeigt, dessen Cameo-Grafik fehlt.

```ini
[AudioVisual]                 ; rulesmd.ini
MissingCameo=XXICON.SHP       ; filename, including the .shp or .pcx extension
```

Der Standardwert ist der Retail `XXICON.SHP`, den das Spiel für einen Typ lädt, dessen eigener Cameo nicht geladen wird. `none` oder `<none>` löscht den Namen, wodurch die Retail-datei verbleibt. Die beiden Haken von Phobos entscheiden dann anhand des kleingeschriebenen Namens:

| Name | Pfad |
| --- | --- |
| nicht `XXICON.SHP`, enthält `.shp` | Das konfigurierte SHP ersetzt das geladene `XXICON.SHP`-Handle, wenn diese Datei geladen wird (`Replace_XXICON_With_New`: `0x715A4D`, `0x716D13`, `0x6CEE31`, `0x6CE8AA`) |
| enthält `.pcx` | über den Retail `XXICON.SHP`, `StripClass_Draw_DrawMissing` (`0x6A99F3`) spaltet den PCX in die 60x48-Zelle, wenn dieser PCX geladen wird |
| irgendetwas anderes oder eine Datei, die nicht geladen wird | der Retail `XXICON.SHP` |

Der PCX-Zweig wird über den Schaftgriff gezogen, sodass zum Laden `XXICON.SHP` erforderlich ist. Ohne sie zeichnet der Typ nichts. Ein Name, der beide Erweiterungen trägt, versucht es zuerst mit dem `.shp`-Zweig und dann mit dem `.pcx`-Zweig.

Der Schlüssel gilt für TechnoType-Cameos und SuperWeaponType-Symbole; Phobos hakt beide `ReadINI`/`Load` Paare. Ein Typ, der über eine eigene Cameo-Grafik verfügt, ist nicht betroffen.

## Wo VERA20K es besitzt

- `rules/native_processing.rs`: Jeder Regeldurchgang liest `MissingCameo` vor seinen Typkörpern, wie es `RulesExt::ExtData::LoadBeforeTypeData` (`0x679A15`) über den 32-Byte-Puffer `PhobosFixedString` tut. Ein späterer Durchgang, dessen Wert leer ist, behält den früheren, und ein Szenario-Reset behält den Wert.
- `rules/ruleset.rs`: `GeneralRules::missing_cameo`, veröffentlicht von diesem beibehaltenen Skalar und standardmäßig `DEFAULT_MISSING_CAMEO`. Offengelegt als `RuleSet::missing_cameo`.
- `render/sidebar_cameo_atlas.rs`: `render_cameo` probiert zuerst die deklarierten, vom Bild abgeleiteten und älteren SHP-Kandidaten aus und erst dann `render_missing_cameo`; `render_superweapon_cameo` macht dasselbe für ein Symbol ohne `SidebarImage=`. `render_missing_cameo` wendet die beiden Zweige oben an und `render_pcx_cameo` wird von Ares `CameoPCX` und diesem Schlüssel geteilt.

## Reste

- Ein Build ohne diese Funktion behält das vorherige Verhalten bei: Ein Typ ohne Cameo-Grafik hat keinen Atlas-Eintrag und die Zelle bleibt im Hintergrund. Der standardmäßige `XXICON.SHP`-Fallback selbst wird nicht außerhalb des Phobos-Builds modelliert.
- Der SHP-Zweig läuft, wenn das Cameo eines Typs geladen wird, und gamemd behält dieses Handle (`+0x6F0`) bei späteren Durchgängen. Ein `MissingCameo=`, das nur eine spätere Ebene (die Modus-INI oder die Karte) setzt, kann daher Typen übersehen, deren Cameo früher geladen wurde. VERA20K zeichnet für jeden Typ den Endwert.
- Ein Typ, dessen eigener `Cameo=` den Namen `XXICON` trägt, lädt auch den Schaftgriff, sodass der Zugarm von Phobos auch einen konfigurierten `.pcx` darüber legt. VERA20K zeichnet `XXICON.SHP` dieses Typs.
- `AltCameo=` behält seine eigene Suche ohne Fallback bei und stimmt mit dem nativen Feld `+0x1F8` überein, das der Hook nicht berührt.
- Jeder Typ ohne Bild erhält eine eigene Kopie des Platzhalters im Cameo-Atlas.
- Der PCX-Zweig greift auf die 60x48-Canvas-Konvention von Ares zurück, anstatt ein Ziel von der Oberfläche neu abzuleiten, da VERA den Seitenleistenatlas zusammensetzt, anstatt in das native `SidebarSurface` zu blitten.
