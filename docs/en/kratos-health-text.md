---
layout: default
title: "Health text"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Health text

Kratos replaces the stock health-bar label with configurable per-class and per-colour
health text, drawn either with the GAME.FNT bitmap font or with custom SHP digits:

```ini
[AudioVisual]
HealthText.Hidden=no
HealthText.Unit.ShowEnemy=no
HealthText.Unit.Offset=0,0
HealthText.Unit.Align=LEFT
HealthText.Unit.Style=FULL
HealthText.Unit.HoverStyle=SHORT
HealthText.Unit.Green.Color=0,252,0
HealthText.Unit.UseSHP=no
HealthText.Unit.SHP=pipsnum.shp

[TANK]
HealthText.Yellow.Style=PERCENT
```

- `[AudioVisual] HealthText.*` sets the global value; `HealthText.<Class>.*` narrows it
  to `Building`, `Infantry`, `Unit` or `Aircraft`, and `<Class>` can be omitted. A colour
  suffix `Green`, `Yellow` or `Red` overrides the generic value for one health band
  (`HealthText.Infantry.Yellow.Color=255,255,0`). For each class Kratos reads the
  generic keys and their colour overrides first, then the class keys and their colour
  overrides; the last value read wins.
- Each `[TechnoType]` inherits its class's resolved `[AudioVisual]` values and then reads
  `HealthText.*` and the colour-suffixed overrides from its own section. Colour overrides
  apply after the generic per-type keys.
- `Hidden=` (default no) turns the feature off. At `[AudioVisual]` level it disables every
  class; per colour it suppresses only that band. `ShowEnemy=` (default no) lets other
  houses see the text, `ShowHover=` (default no) shows it while the object is hovered and
  unselected, and `Offset=x,y` (default `0,0`) shifts the anchor.
- `Style=` is used while selected and `HoverStyle=` while only hovered. Styles are
  `FULL`, `SHORT` and `PERCENT`: `FULL` is `health/strength` (`health|strength` for
  buildings), `SHORT` is the current health and `PERCENT` is the truncated percentage.
  `Building`, `Unit` and `Aircraft` default to `FULL`; `Infantry` defaults to `SHORT`.
  Every `HoverStyle` defaults to `SHORT`.
- Text mode uses `Color=` (defaults `0,252,0`, `252,212,0`, `252,0,0` for green, yellow
  and red), `ShadowOffset=` (default `1,1`) and `ShadowColor=` (default `82,85,82`).
  `Align=` accepts `LEFT`, `CENTER` and `RIGHT` (default `LEFT`); buildings always draw
  left-aligned as documented.
- `UseSHP=yes` (default no) draws digits from `SHP=` (default `pipsnum.shp`) instead of
  the bitmap font, using `ImageSize=` (default `5,8`) for glyph advance and layout.
  Frames follow `0123456789+-*/|%` from `ZeroFrameIndex=`, whose defaults are `0`, `15`
  and `30` for green, yellow and red. The strip is loaded with `palette.pal` during
  loading and drawn centred with the stock pip material.
- Health text appears only when the stock health bar would draw, using the same
  selection, hover, permanent-bar and visibility admission (`HealthBar.Hide=` still
  disables it). Its health-band split matches the stock health bar. `HealthText.*` keys
  are Kratos reads and turn Kratos on in Auto; customized values enter the multiplayer
  rules digest while games with the defaults keep their previous digest.

RESIDUAL: VERA measures the GAME.FNT text with the retail `BitFont` atlas (cell height
17) and matches the native RGB565 text colour round trip; any 1 px difference from
`BitFont__MeasureText` is not investigated. During wheel zoom the status pass scales
health text and SHP digits with the tactical view. Below 100%, the stock pips
shrink with them.
Both `PrintOffset=` (the key the local KratosPP source reads) and the manual's `Offset=`
are accepted; when both are present `Offset=` wins. `IsHouseColor`, `MaxFrameIndex`,
`Wrap` and `NoNumbers` are not ported.
