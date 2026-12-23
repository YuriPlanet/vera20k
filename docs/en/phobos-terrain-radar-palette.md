---
layout: default
title: "Terrain radar color and art palette"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Terrain radar color and art palette

`MinimapColor=` is a Phobos rules key: authoring it turns the extension on for the match, and with the switch off terrain objects keep the stock radar color. `Palette=` is an ART key read from the terrain type's own section, so a section that declares it uses it, as with the other Phobos ART keys; stock ART declares none, so retail data keeps the theater palette.

## Radar color

```ini
[SOMETERRAINTYPE]         ; TerrainType, rules.ini
MinimapColor=12,34,56     ; R,G,B, optional
```

`CellClass_CellColor_TerrainRadarColor @ 0x0047C065` replaces the color both halves of the stock radar cell color would use with `MinimapColor`. VERA paints the whole terrain-object cell with it. Phobos skips a `RadarInvisible=yes` type before reading the color; VERA's radar does not test `RadarInvisible` for terrain objects yet (see residuals), so such a type stays painted with its `MinimapColor`. The key lives on the processed type and on each live object's projection, so a cell whose terrain object is removed returns to the terrain color.

`MinimapColor=` with a malformed value keeps the previous value; with Phobos off for the match (the launch setting or `[General] Phobos=no`) the key is not read; an absent key is the stock 200,200,160 terrain-object color.

## Art palette

```ini
; art.ini
[SOMETERRAINTYPE]         ; TerrainType, section named by the type's Image
Palette=MYTERRAIN         ; base name, no .pal and no theater suffix
```

`TerrainClass_Draw_Palette @ 0x0071C2BC` swaps the draw palette for the type's `PaletteFile`, which Phobos fills from ART with `TerrainTypeExt::PaletteFile.Read(..., "Palette")`. The name is the base Phobos passes to `ColorScheme::GeneratePalette`, which appends the three-letter theater suffix and `.pal`, so `Palette=MYTERRAIN` reads `MYTERRAINTEM.PAL` in temperate. VERA resolves it the same way: `MYTERRAIN` + the theater extension + `.pal`.

A missing file leaves the stock theater or tiberium palette in place, matching Phobos's developer warning and its null palette.

## Residuals

- Phobos tints the custom palette with the owning House's color scheme (`pPalettes->Items[colorSchemeIndex]->LightConvert`, the wall owner's House on a wall cell, otherwise the current player's). VERA decodes the palette without a House light-convert pass, so a terrain type whose palette expects that tint draws unremapped colors. The same applies to the stock theater palette today.
- The palette is loaded once when the overlay atlas is built. A rules or ART reload during a match does not rebuild it until the atlas is rebuilt, while Phobos rebuilds `Palette` on INI load.
- Phobos reads `MinimapColor` with its `Nullable` rules reader, so `<default>` clears an earlier value back to the stock color; VERA's reader accepts the same clearing tokens, but only the last rules layer read is kept, as with every other Phobos nullable key.

- Phobos tests `RadarInvisible` before it applies `MinimapColor`, so a `RadarInvisible=yes` terrain type never reaches the custom color. VERA's radar classifies a terrain-object cell from its occupation alone and has not tested `RadarInvisible` for terrain objects, so such a type is painted with its stock or custom color. The stock color had the same gap before this key existed.
- A live terrain object copies its type's color when it is created and saves that copy. Saves written before this feature have no such field; migration fills "no key", so those objects keep the stock color under new rules that set `MinimapColor` until they are placed or generated again. Phobos reads the type live and has no such difference.

The fields are retained on the rules and terrain owners for a saved load, and both keys are presentation only, so neither enters the simulation configuration hash.