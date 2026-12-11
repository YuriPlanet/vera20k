---
layout: default
title: "Optionaler Phobos-Auftritt fehlt"
lang: de
---

# Optionaler Phobos-Auftritt fehlt

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

VERA20K portiert Phobos' `[AudioVisual] MissingCameo=`. Jeder Build enthält es,
und der Laufzeit-Schalter von Phobos entscheidet, ob es wirkt. Der Schlüssel
selbst schaltet Phobos ein, sofern nicht `[General] Phobos=no` gesetzt ist oder
der Phobos-Schalter des Startprogramms auf Off steht. Wenn es wirkt, ersetzt es
den Platzhalter, den die Seitenleiste für einen Typ ohne Cameo-Grafik zeigt.

```ini
[AudioVisual]                 ; rulesmd.ini
MissingCameo=XXICON.SHP       ; Dateiname, einschließlich .shp- oder .pcx-Endung
```

Der Standardwert ist der Retail `XXICON.SHP`, den das Spiel für einen Typ lädt,
dessen eigener Cameo nicht geladen wird. `none` oder `<none>` löscht den Namen,
wodurch die Retail-Datei verbleibt. Die beiden Haken von Phobos entscheiden dann
anhand des kleingeschriebenen Namens:

| Name | Pfad |
| --- | --- |
| nicht `XXICON.SHP`, enthält `.shp` | Das konfigurierte SHP ersetzt das geladene `XXICON.SHP`-Handle, wenn diese Datei geladen wird (`Replace_XXICON_With_New`: `0x715A4D`, `0x716D13`, `0x6CEE31`, `0x6CE8AA`) |
| enthält `.pcx` | Im Draw-Aufruf des Retail-Handles blittet `StripClass_Draw_DrawMissing` (`0x6A99F3`) den PCX in die 60x48-Zelle und überspringt das SHP-Zeichnen, wenn dieser PCX geladen wird |
| irgendetwas anderes oder eine Datei, die nicht geladen wird | der Retail `XXICON.SHP` |

Der PCX-Zweig läuft nur, wenn das Retail-`XXICON.SHP`-Handle geladen wurde;
wenn der PCX geladen wird, kehrt der Haken vor dem SHP-Zeichnen zurück. Ohne
geladenes Retail-Handle zeichnet der Typ nichts. Ein Name mit beiden Endungen
versucht zuerst den `.shp`-Zweig und dann den `.pcx`-Zweig.

Der Schlüssel gilt für TechnoType-Cameos und SuperWeaponType-Symbole; Phobos
hakt beide `ReadINI`/`Load`-Paare. Ein Typ mit eigener Cameo-Grafik ist nicht
betroffen.

## Wo VERA20K es besitzt

- `rules/native_processing/pass_processor.rs`: Jeder Regeldurchgang liest
  `MissingCameo` vor seinen Typkörpern, wie es
  `RulesExt::ExtData::LoadBeforeTypeData` (`0x679A15`) über den 32-Byte-Puffer
  `PhobosFixedString` tut. Der Lesevorgang ist als Phobos-Lesen markiert, sodass
  der Schlüssel allein die Erweiterung einschaltet. Ein späterer Durchgang mit
  leerem Wert behält den früheren, `none` löscht ihn, und ein Szenario-Reset
  behält den Wert.
- `rules/ruleset/general.rs`: `GeneralRules::missing_cameo`, veröffentlicht aus
  diesem beibehaltenen Skalar mit dem Standardwert `DEFAULT_MISSING_CAMEO`.
  Offengelegt als `RuleSet::missing_cameo` und in `rules/ruleset/loading.rs`
  projiziert.
- `rules/native_processing/registry_state.rs`: Der beibehaltene Wert wird als
  `NativeRulesRegistryState::rules_missing_cameo` gespeichert. Saves älterer
  Writer werden bei der Migration über die Füllung auf den Retail
  `XXICON.SHP` gesetzt.
- `render/sidebar_cameo_atlas.rs`: `render_cameo` probiert zuerst die
  deklarierten, vom Bild abgeleiteten und älteren SHP-Kandidaten und erst dann
  `render_placeholder_cameo`, das `rules.phobos()` prüft und dann
  `render_missing_cameo` aufruft; `render_superweapon_cameo` macht dasselbe für
  ein Symbol ohne `SidebarImage=`. `render_missing_cameo` wendet die beiden
  Zweige oben an, und `render_pcx_cameo` wird von Ares `CameoPCX` und diesem
  Schlüssel geteilt.

## Reste

- Der SHP-Zweig läuft, wenn das Cameo eines Typs geladen wird, und gamemd
  behält dieses Handle (`+0x6F0`) bei späteren Durchgängen. Ein
  `MissingCameo=`, das nur eine spätere Ebene (die Modus-INI oder die Karte)
  setzt, kann daher Typen übersehen, deren Cameo früher geladen wurde. VERA20K
  zeichnet für jeden Typ den Endwert.
- Ein Typ, dessen eigener `Cameo=` den Namen `XXICON` trägt, lädt auch das
  Retail-Handle, sodass der Zeichenzweig von Phobos auch einen konfigurierten
  `.pcx` darüber legt. VERA20K zeichnet `XXICON.SHP` dieses Typs.
- `AltCameo=` behält seine eigene Suche ohne Fallback bei und stimmt mit dem
  nativen Feld `+0x1F8` überein, das der Hook nicht berührt.
- Jeder Typ ohne Grafik erhält eine eigene Kopie des Platzhalters im
  Cameo-Atlas.
- Der PCX-Zweig verwendet die 60x48-Canvas-Konvention von Ares, statt ein Ziel
  von der Oberfläche neu abzuleiten, da VERA den Seitenleistenatlas
  zusammensetzt, anstatt in das native `SidebarSurface` zu blitten.
- Der PCX-Zweig lädt 8-Bit-indexierte PCX-Dateien. Ein 3-Ebenen-24-Bit-PCX
  fällt auf `XXICON.SHP` zurück; Phobos' separater `RGB_PCX_Loader`-Hook gehört
  nicht zum Port dieses Schlüssels.
