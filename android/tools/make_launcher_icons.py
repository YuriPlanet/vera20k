#!/usr/bin/env python3
"""Render the Android launcher icons from the project's two source PNGs.

The desktop picks its window icon at run time (`src/app/window_icon.rs`): the
retail red star read out of the player's `GAME.EXE`, or VERA's artwork. An
Android launcher icon has to be a packaged resource, so both are rendered here
once and checked in:

  .github/release/icon.png       the red star the release packages ship
  src/app/title_bar_logo@2x.png  the macOS title bar's logo, whose VERA emblem
                                 is drawn here on a radar: Android's default
                                 icon, the one the VERA Icon box selects.
                                 The generated standalone `ic_launcher_vera*`
                                 PNGs are All Rights Reserved (not GPLv3), and
                                 neither those nor `title_bar_logo@2x.png` grant
                                 trademark or branding rights (see
                                 `LEGAL.md#vera20k-branding`).

Run from the repository root with Pillow available:

  python android/tools/make_launcher_icons.py

`docs/en/android.md` records why the icons are generated rather than shipped as a
single drawable.
"""

from __future__ import annotations

import math
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[2]
RES = ROOT / "android/vera-activity/src/main/res"

# Android's launcher icon densities, in dp.
DENSITIES = {
    "mdpi": 1.0,
    "hdpi": 1.5,
    "xhdpi": 2.0,
    "xxhdpi": 3.0,
    "xxxhdpi": 4.0,
}

# A launcher icon is 48 dp; an adaptive icon's foreground is 108 dp with the
# artwork kept inside the 72 dp safe zone so any mask crop keeps it visible.
LEGACY_DP = 48
ADAPTIVE_DP = 108
SAFE_ZONE_DP = 72

RETAIL_ICON = ROOT / ".github/release/icon.png"

# The title-bar logo is the emblem followed by "20K"; the emblem is its left
# 40 x 44 pixels.
VERA_LOGO = ROOT / "src/app/title_bar_logo@2x.png"
VERA_EMBLEM_BOX = (0, 0, 40, 44)

# VERA's icon is drawn once with the launcher's visible 72 dp this many pixels
# wide, on a canvas covering the whole 108 dp so the launcher's motion effects
# find radar there too, then scaled down for every density. Sizes and widths
# below are pixels at this scale; radii are fractions of the visible width.
VIEWPORT_PX = 432
CANVAS_PX = VIEWPORT_PX * ADAPTIVE_DP // SAFE_ZONE_DP
CENTRE = CANVAS_PX / 2

RADAR_INNER = (8, 34, 54)  # the screen's colour at the centre...
RADAR_OUTER = (2, 9, 18)  # ...and towards the edge
RADAR_LINE = (95, 215, 255)
RADAR_SWEEP = (40, 185, 255)
RADAR_BEAM_CORE = (225, 250, 255, 235)
RADAR_BLIP = (160, 240, 255)
RADAR_GLOW = (30, 105, 230)
RING_RADII = (0.25, 0.41)
RING_ALPHA = 60
# The beam points up and right; its trail fades over the arc behind it.
BEAM_ANGLE = math.radians(-48)
TRAIL_ARC = math.radians(85)
TRAIL_ALPHA = 0.42
# One blip just behind the beam: degrees behind it, radius, dot radius.
BLIP = (14, 0.37, 4.0)
# The emblem's height, and the dark halo that keeps radar lines off its edge.
EMBLEM_HEIGHT = 0.54
HALO_COLOUR = (0, 3, 8)


def dominant_colour(image: Image.Image) -> tuple[int, int, int]:
    """The opaque pixels' median colour, the adaptive icon's background."""
    raw = image.tobytes()
    opaque = [
        (raw[i], raw[i + 1], raw[i + 2])
        for i in range(0, len(raw), 4)
        if raw[i + 3] > 200  # ignore the soft transparent rim
    ]
    if not opaque:
        return (0, 0, 0)
    channels = list(zip(*opaque))
    return tuple(sorted(channel)[len(channel) // 2] for channel in channels)  # type: ignore[return-value]


def render(source: Image.Image, size: int) -> Image.Image:
    return source.resize((size, size), Image.LANCZOS)


def smoothstep(edge0: float, edge1: float, x: float) -> float:
    t = max(0.0, min(1.0, (x - edge0) / (edge1 - edge0)))
    return t * t * (3 - 2 * t)


def radius_map() -> Image.Image:
    """Distance from the centre: 0 there, 255 at the visible area's corners and
    beyond. Pillow's `radial_gradient` measure, carried on over the canvas."""
    grid = 256 * CANVAS_PX // VIEWPORT_PX
    half = grid // 2
    rad = Image.new("L", (grid, grid))
    rad.putdata([
        min(255, int(math.sqrt(((x - half) ** 2 + (y - half) ** 2) * 2.0)))
        for y in range(grid)
        for x in range(grid)
    ])
    return rad.resize((CANVAS_PX, CANVAS_PX), Image.BICUBIC)


def flat(colour: tuple[int, ...]) -> Image.Image:
    return Image.new("RGB", (CANVAS_PX, CANVAS_PX), colour)


def radar_background() -> Image.Image:
    """The quiet radar: two rings, a soft sweep, one blip, a blue glow."""
    rad = radius_map()
    base = Image.composite(
        flat(RADAR_OUTER),
        flat(RADAR_INNER),
        rad.point(lambda v: int(255 * min(1.0, v / 255) ** 1.1)),
    )

    # The sweep's trail: brightest at the beam, fading anticlockwise behind it,
    # and clear of the middle where the emblem sits.
    trail = []
    for y in range(CANVAS_PX):
        dy = y + 0.5 - CENTRE
        for x in range(CANVAS_PX):
            dx = x + 0.5 - CENTRE
            behind = (BEAM_ANGLE - math.atan2(dy, dx)) % (2 * math.pi)
            level = 0.0 if behind > TRAIL_ARC else (1 - behind / TRAIL_ARC) ** 2.4
            radius = math.hypot(dx, dy) / (VIEWPORT_PX / 2)
            trail.append(int(255 * TRAIL_ALPHA * level * smoothstep(0.10, 0.40, radius)))
    sweep = Image.new("L", (CANVAS_PX, CANVAS_PX))
    sweep.putdata(trail)
    image = Image.composite(flat(RADAR_SWEEP), base, sweep).convert("RGBA")

    def faded_from_centre(layer: Image.Image, inner: float, outer: float) -> Image.Image:
        fade = rad.point(lambda v: int(255 * smoothstep(inner, outer, v / 255)))
        layer.putalpha(ImageChops.multiply(layer.getchannel("A"), fade))
        return layer

    def layer() -> Image.Image:
        return Image.new("RGBA", (CANVAS_PX, CANVAS_PX), (0, 0, 0, 0))

    rings = layer()
    draw = ImageDraw.Draw(rings)
    for i, fraction in enumerate(RING_RADII):
        r = fraction * VIEWPORT_PX
        box = (CENTRE - r, CENTRE - r, CENTRE + r, CENTRE + r)
        draw.ellipse(box, outline=RADAR_LINE + (RING_ALPHA - 12 * i,), width=2)
    image.alpha_composite(faded_from_centre(rings, 0.18, 0.42))

    # The beam's bright core over a soft glow, run off the canvas edge.
    end = (
        CENTRE + CANVAS_PX * math.cos(BEAM_ANGLE),
        CENTRE + CANVAS_PX * math.sin(BEAM_ANGLE),
    )
    beam = layer()
    ImageDraw.Draw(beam).line((CENTRE, CENTRE) + end, fill=RADAR_SWEEP + (230,), width=5)
    beam = beam.filter(ImageFilter.GaussianBlur(4))
    ImageDraw.Draw(beam).line((CENTRE, CENTRE) + end, fill=RADAR_BEAM_CORE, width=2)
    image.alpha_composite(faded_from_centre(beam, 0.12, 0.40))

    behind_deg, fraction, dot = BLIP
    angle = BEAM_ANGLE - math.radians(behind_deg)
    x = CENTRE + fraction * VIEWPORT_PX * math.cos(angle)
    y = CENTRE + fraction * VIEWPORT_PX * math.sin(angle)
    level = max(0.25, 1 - behind_deg / 200)
    halo, blip = layer(), layer()
    ImageDraw.Draw(halo).ellipse(
        (x - 16, y - 16, x + 16, y + 16), fill=RADAR_BLIP + (int(150 * level),)
    )
    ImageDraw.Draw(blip).ellipse(
        (x - dot, y - dot, x + dot, y + dot), fill=RADAR_BLIP + (int(255 * level),)
    )
    image.alpha_composite(halo.filter(ImageFilter.GaussianBlur(7)))
    image.alpha_composite(blip)

    # A blue glow behind the emblem, then a vignette towards the edge.
    glow = rad.point(lambda v: int(255 * 0.42 * max(0.0, 1 - (v / 255) / 0.55) ** 2))
    shaded = Image.composite(flat(RADAR_GLOW), image.convert("RGB"), glow)
    vignette = rad.point(
        lambda v: int(255 * 0.55 * max(0.0, ((v / 255) - 0.62) / (1 - 0.62)) ** 1.6)
    )
    return Image.composite(flat((0, 0, 0)), shaded, vignette)


def emblem_foreground() -> Image.Image:
    """The title-bar emblem, centred over its dark halo on a clear canvas."""
    emblem = Image.open(VERA_LOGO).convert("RGBA").crop(VERA_EMBLEM_BOX)
    emblem = emblem.crop(emblem.getchannel("A").point(lambda v: 255 if v > 6 else 0).getbbox())
    height = int(VIEWPORT_PX * EMBLEM_HEIGHT)
    emblem = emblem.resize((round(emblem.width * height / emblem.height), height), Image.LANCZOS)
    at = ((CANVAS_PX - emblem.width) // 2, (CANVAS_PX - emblem.height) // 2)

    canvas = Image.new("RGBA", (CANVAS_PX, CANVAS_PX), (0, 0, 0, 0))
    silhouette = Image.new("RGBA", emblem.size, HALO_COLOUR + (255,))
    silhouette.putalpha(emblem.getchannel("A"))
    canvas.alpha_composite(silhouette, at)
    canvas = canvas.filter(ImageFilter.GaussianBlur(10))
    canvas.putalpha(canvas.getchannel("A").point(lambda v: min(255, int(v * 1.7))))
    canvas.alpha_composite(emblem, at)
    return canvas


def write_adaptive_icon(name: str, background: str) -> None:
    anydpi = RES / "mipmap-anydpi-v26"
    anydpi.mkdir(parents=True, exist_ok=True)
    (anydpi / f"ic_launcher_{name}.xml").write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
        f'    <background android:drawable="{background}" />\n'
        f'    <foreground android:drawable="@mipmap/ic_launcher_{name}_foreground" />\n'
        "</adaptive-icon>\n",
        encoding="utf-8",
    )


def square_icon(name: str, path: Path) -> str:
    """A whole square icon inside the safe zone, on its median colour. Returns
    the colour's resource line."""
    source = Image.open(path).convert("RGBA")
    for density, factor in DENSITIES.items():
        folder = RES / f"mipmap-{density}"
        folder.mkdir(parents=True, exist_ok=True)

        legacy = render(source, round(LEGACY_DP * factor))
        legacy.save(folder / f"ic_launcher_{name}.png")

        canvas_px = round(ADAPTIVE_DP * factor)
        artwork = render(source, round(SAFE_ZONE_DP * factor))
        canvas = Image.new("RGBA", (canvas_px, canvas_px), (0, 0, 0, 0))
        offset = (canvas_px - artwork.width) // 2
        canvas.paste(artwork, (offset, offset), artwork)
        canvas.save(folder / f"ic_launcher_{name}_foreground.png")

    write_adaptive_icon(name, f"@color/ic_launcher_{name}_background")
    red, green, blue = dominant_colour(source)
    colour = f"#{red:02X}{green:02X}{blue:02X}"
    return f'    <color name="ic_launcher_{name}_background">{colour}</color>'


def radar_icon(name: str) -> None:
    """The VERA emblem as the foreground layer over a radar background layer."""
    background = radar_background()
    foreground = emblem_foreground()
    whole = background.convert("RGBA")
    whole.alpha_composite(foreground)
    margin = (CANVAS_PX - VIEWPORT_PX) // 2
    far = margin + VIEWPORT_PX
    visible = whole.crop((margin, margin, far, far)).convert("RGB")
    for density, factor in DENSITIES.items():
        folder = RES / f"mipmap-{density}"
        folder.mkdir(parents=True, exist_ok=True)
        render(visible, round(LEGACY_DP * factor)).save(folder / f"ic_launcher_{name}.png")
        canvas_px = round(ADAPTIVE_DP * factor)
        render(background, canvas_px).save(folder / f"ic_launcher_{name}_background.png")
        render(foreground, canvas_px).save(folder / f"ic_launcher_{name}_foreground.png")
    write_adaptive_icon(name, f"@mipmap/ic_launcher_{name}_background")


def main() -> None:
    RES.mkdir(parents=True, exist_ok=True)
    colours = [square_icon("retail", RETAIL_ICON)]
    radar_icon("vera")
    (RES / "values/ic_launcher_backgrounds.xml").write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<resources>\n' + "\n".join(colours) + "\n</resources>\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    main()
