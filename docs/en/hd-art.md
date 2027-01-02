# HD art

A VERA-only switch for the battlefield, the sidebar and the interface. With HD
art on and an HD art pack installed, the battlefield draws buildings, infantry,
effects, the map's tiles, overlays, trees and voxel units from 2x or 4x art
(upscaled by AI, for example), from 100% zoom up, and the sidebar
draws its cameos and frame from HD pictures. A pack can also lay the map's
ground from seamless materials, zoomed out too
([Ground materials](#ground-materials)). The menus, the loading screens, the
pointers and the health bars come from HD pictures too, and text drawn larger
than its own pixels has smooth outlines ([HD interface](#hd-interface)). A
pack's art shows as soon as its mod runs;
[Options or Page Up](#options-and-the-hd-art-key) turns it off, and it stays
off until you turn it on again. Without an active pack the game uses the
original art, including the [automatic sidebar filtering](#hd-sidebar).

A unit's health bar stays over the unit and follows the camera scale
continuously. These changes affect only presentation. Nothing reaches the simulation, a save, a replay or the
network, so players in one match can use different settings.

## Install an HD art pack

An HD art pack installs like any mod: a folder in `Mods` (docs/en/modding.md)
holding `hd_art/pack`, with an optional `mod.ini`:

```
Mods/
  My HD Pack/
    mod.ini
    hd_art/
      pack/
        reference.pal
        <hash>.png ...
        palettes/<name>/reference.pal
        palettes/<name>/<hash>.png ...
        terrain/<hash>.png ...
        ground/plans_<name>.tsv ...
        objects/<hash>.png ...
        sidebar/<hash>.png ...
        interface/<hash>.png ...
        interface/<hash>.webm ...
        voxels/<hash>.png ...
```

Any `<name>.png` of a pack may ship as `<name>.webp` instead (a still or
animated WebP, the same size and frames), the rule every picture follows
(`picture_file::find_picture`); the PNG wins where both are.
`python3 -m tools.webp_twins <pack> <new pack>` converts a pack: each frame
takes the lowest lossy quality whose SSIMULACRA2 score against the PNG is at
least 90 at 1:1, else lossless; house-colour masks and ground plan sheets are lossless.

Pick it in the Mods menu, or import its ZIP with Add Mod. A gameplay mod can
ship its own `hd_art/pack` the same way, for its own art. The selected mod's
pack is the one drawn; `VERA20K_HD_ART_PACK=<folder>` replaces it for one
process.

HD art can be on only while the running mod brings a pack. Without one the
Options list offers Off alone and its help says an HD art pack mod is needed,
Page Up in a match says the same and changes nothing, and the saved choice
waits for the next pack.

The pre-match check of a mod's files leaves `hd_art` out (`app::mod_files`):
players with and without a pack play together, and the pictures are not read
before a match. A pack only changes what one player sees.

## Options and the HD art key

Options' **HD art** list (General page; Extensions on the launcher) is Off or
On, applied to the next frame. It starts On. In a match, **Page Up** (Keyboard
Options, VERA category: HD art) flips the same setting at once and saves it;
the zoom stays where it is. The mouse wheel zooms in to 400%; a match starts at
100%, as without HD art, and the HD art shows there too. Zooming above 100%
also sharpens voxel vehicles and their shadows without an HD art pack.

## Settings

`[VERA] HdArtWithPack=yes|no` in `VERA.INI` (the settings folder's profile),
`yes` by default, is one switch for every pack. It replaced `HdArt=`, which
started off and which every options save wrote as `no`, chosen or not. The game
no longer reads that key and removes it with the next save.

## Captures

Runs without a window (captures, the setup screens' map previews and replay
videos) never read the player's settings. They keep the original art unless
`VERA20K_HD_ART` asks for the pack's.

`VERA20K_HD_ART=0|1|debug` replaces the switch for one process, so a tactical
capture can take before and after pictures with one build. `debug` is on with
the HD art tinted green, the HD voxels cyan and the HD terrain magenta.
`VERA20K_HD_CAPTURE_ZOOM=<percent>` (50 to 400) holds the wheel zoom, since
captures have no wheel gesture, and has the pack's pictures read before the
frame that needs them is drawn.

## HD art

The battlefield draws once, at the window's resolution, through a camera
that carries the wheel zoom (docs/en/zoom-one-pass.md). While that camera
is at 100% or zoomed in (`hd_art::HD_MIN_ZOOM`) with HD art on, the
ordinary world blitters sample the HD art in place of the 1x art
(`render::hd_art::bind_hd_twins`, once a frame): the same instances, the
same light, Z, palette rows and house ramps, with the colour from the art and
outlines drawn smooth ([Outlines and shadows](#outlines-and-shadows)). 100%
shows the 2x art averaged to 1x, a zoom between 100% and 200% averages what
lies under each pixel and 200% or more magnifies it. Zoomed out below
100%, the 1x art draws, but for a pack's
[ground materials](#ground-materials) and [object pictures](#object-pictures).
HD art shows wherever the 1x frame draws, also under
units, effects and fog edges. Not on the WebGL2 fallback.

The art lives in a pack folder ([Install an HD art pack](#install-an-hd-art-pack)). It holds `reference.pal` and one `<hash>.png` per
frame, either 2x or 4x the frame's stored rectangle, alpha for coverage. The
engine detects 2x and 4x per file, so a pack can mix both freely. The hash
is FNV-1a 64 over the frame's width and height (u16 little-endian) and its
palette indices, so a frame finds its art whatever type, theater or mod draws
it. `VERA20K_HD_DUMP=<folder>` writes `<hash>.idx` (u16 width, u16 height,
indices) for every such frame on screen the pack lacks; an offline
upscaler turns those into pack files.

A picture is right only for frames drawn in a palette like the one it was
made in, `reference.pal` beside it. The pack folder's own is for the units'
palettes (`UNITTEM.PAL`): buildings, infantry, building animations. The game
draws most explosions, fire, smoke, debris and muzzle flashes in `ANIM.PAL`,
projectiles without `AnimPalette=` in `PALETTE.PAL`, and waterfalls in the
theater's `ISO*.PAL`. A pack holds each of those in a folder of its
`palettes`, under any name, with that palette file as its `reference.pal`.
A frame takes its picture from the folder whose palette is closest to the one
it is drawn in, whatever its house colours, so each palette has one folder.
It draws 1x when that folder has no picture of it, and when no palette is
close (within a mean distance of 40 between the colours). `VERA20K_HD_DUMP`
writes the frames a folder lacks to the folder of that name, and those of a
palette the pack has no folder for to a new one, beside its `reference.pal`. In
a palette whose entries 16 to 31 are not a ramp from bright to dark, as
`ANIM.PAL`'s are not, they are colours like the others.

Every indexed frame of the SHP sprite atlas takes part: buildings, their
animations and bibs, infantry, and the effects (explosions, fire, smoke,
debris, muzzle flashes, SHP projectiles and particles). A frame drawn while
HD art draws is asked for (`hd_art::ShpHd`); desktop reader threads
(`render::hd_loader`) open and decode its picture and put the frame together
(`render::hd_outline`), and once it is back it goes on an HD page of the
sprite atlas (at most five 2x pages of 4096x4096 for 2048x2048 1x pixels, plus
at most four lazy 4x pages of 4096x4096 for 1024x1024 1x pixels allocated only
when 4x files are loaded): a palette
index for each HD texel, and the art stored against the pack's reference
palette at that index, so the draw moves it to the frame's real palette row
(theater colours by difference, house colour by brightness along the house
ramp). On 2x frames the outline is derived from the 1x silhouette; on 4x frames
the picture keeps its own alpha coverage and assigns house indices cleanly
along team-coloured areas without leaking emissive indices. Near those areas a
4x texel redder than every other 1x pixel within two loses the excess: it is
the picture's own red bleeding over the border. Where house colour meets another, each texel takes the side its
picture shows. The frame draws 1x until then, and from that page afterwards.
Once the pages are full, frames that nothing has drawn for ten seconds give
up their room (`render::hd_shelves`) and are read again when they are drawn
again; a frame that finds no room draws 1x and tries again. A capture with
`VERA20K_HD_CAPTURE_ZOOM` reads the pictures on screen at once.

## Outlines and shadows

A picture's alpha has only the 1x frame's steps, so the outline is made from
the frame itself: the smoothest line that keeps the middle of every 1x pixel
on its own side. A slope drawn in steps becomes a slope, a mast one pixel
wide stays one, and any pack gains by it. Edges are soft, by how much of a
pixel the frame covers.

- What stores its depth (building bodies and bibs) is cut at half cover, for
  the reason [Object pictures](#object-pictures) give. Its soft edge is one
  more draw after the building's shadows, which stores no depth
  (`draw_state::FX_EDGE`).
- A shadow frame (a mask of index 1, the second half of a building's or an
  animation's SHP) needs no picture: it goes on HD pages of its own (at most
  five, a fifth of the others' size in memory) as its smooth mask. A shadow
  darkens whole the pixels it covers half of and fades out past
  them; that edge stores no depth either, and shows only where no whole shadow
  lies (`terrain_depth.wgsl` `fs_depth_shadow_edge`). So do the shadows of trees
  and other object pictures; pure black overlay shadow stencils (rocks, walls,
  crates and bridges on `BridgeAtlas`) also gain smooth 2x outlines
  automatically without pack art.
- The shadows of voxel units are stencils, smoothed as they are drawn
  (`sprite_voxel_shader.wgsl` `shadow_cover`): the 1x one, or above 100% zoom
  the double-resolution one ([HD voxels](#hd-voxels)). Under a unit drawn as a
  [voxel picture](#voxel-pictures), the whole stencil lies below the picture
  instead of round a mask of the voxel body, whose outline is not the picture's.
- Voxel pictures have soft edges as well.

With HD art off, or zoomed out, none of this draws.

## HD voxels

Above 100% zoom, voxel vehicles use a double-resolution image for both
colour and the outer edge. The renderer keeps the half-pixel positions
of the original model. Vehicle shadows use the same spacing. The hull,
turret and barrel mask the shadow at each sample so the shadow can reach
the tracks without darkening them. Native lighting, team colours and
depth still apply. At 100% and below the game uses the original image.
With HD art on, the shadows' edges are also drawn smooth
([Outlines and shadows](#outlines-and-shadows)).

The unit atlas keeps the HD indices until the first close view. Both
stable and animated images use GPU textures that grow by rows. Each HD
sample takes one byte. Native-only images use separate bindings so that a
zero on an HD page always means a transparent pixel. After upload the
CPU keeps four coverage bits per native pixel, packed two pixels per
byte, to mask shadows again. Stable poses drawn before zooming in get
the same detail as later ones. A page too wide for the device uses its
native image.

## Voxel pictures

A pack can also draw a voxel vehicle from pictures, one for each of the 32
headings its parts turn through: `voxels/<hash>.png`. A vehicle without a
turret has one such file; one with a turret has two, the body without its
turret, and the turret with its barrel. The hash is FNV-1a 64 over the bytes
of the body's VXL file, or of the turret's followed by the barrel's when it
has one (`GTNKTUR.VXL`, then `GTNKBARL.VXL`), so a picture never replaces
another model. At 100% or zoomed in with HD art on, the pictures draw in
place of the voxel pictures. Off, or zoomed out below 100%, the voxels draw.

- An APNG (or an animated WebP, `.webp`) of 32 whole frames, or a positive
  multiple of 32 for multi-frame HVA animations (such as spinning Gattling
  barrels or helicopter rotors). Within each 32-frame animation bank, frame 0
  points straight up the screen and each next frame is turned 11.25 degrees
  clockwise (North is frame 4). The body's picture takes the bank of the
  body's HVA frame, the turret-and-barrel picture the turret's. A 32-frame
  picture reuses its single pose for all HVA frames.
- 4 pixels per game pixel: both sides are multiples of 4, up to 1024. The
  middle of the picture is the point the voxel draws from (its model's
  origin): for a turret, its pivot, which the game places by `TurretOffset=`.
  A partly covered pixel is partly drawn.
- A turret's barrel is drawn at its rest pitch, the type's `FireAngle=` (8
  unless set, one step of 11.25 degrees up). The voxel barrel starts level
  when the vehicle appears, and each heading keeps the pitch it was first
  drawn at, so a voxel can show a level barrel where the picture does not.
- `<hash>.mask.png` beside it, the same size and frames, marks in red (128 or
  more) the pixels that take the owner's colour by their brightness, and in
  green the ones light leaves alone, as a `Picture=` mask does
  (docs/en/picture-model-art.md).
- No shadow: the game still draws the voxel's, whole and smooth
  ([Outlines and shadows](#outlines-and-shadows)).
- The draw blends the 4x picture and a 2x copy of it, so the zooms just above
  100% stay sharp.

It draws multi-frame HVA animations too. For a vehicle on a slope or a pitched
rocket the game makes a tilted picture itself (`render::hd_tilt`), off the
render thread, so a pack needs none: the voxel model, tilted, says which point
of the vehicle each pixel shows, and its colour comes from the level pictures,
from another heading's where this one does not show that side. For ground
vehicles there is one for each tilt of the ground and one halfway between two,
made the first time a vehicle comes there in that heading; the nearest one
ready, the level picture included, leans the rest of the way to the ground.
For pitched rockets there is one every 3 degrees of pitch (from −90° to +90°),
leaning the rest of the way smoothly between steps. A tunnelling vehicle keeps
its voxel, and so does every vehicle until all its pictures are read, off the
render thread: a turret picture without the body's, or the reverse, is not
drawn. A vehicle
whose turret picks between models (an IFV) takes the picture of the one it
shows. One with both a `TurretOffset=` and a separate barrel (a Flak Track)
draws its combined turret-and-barrel picture at the offset turret pivot
(without reproducing the native pitched-barrel pivot drift). The place, depth,
light, cloaking and shadow are the voxel's, and nothing else changes: the type
stays a voxel type in the simulation.

The voxel gun on a building (`TurretAnimIsVoxel=`: a Sentry Gun, a Grand
Cannon, a deployed Slave Miner) takes one picture too, placed at its
`TurretAnimX=`/`TurretAnimY=` point. It is named by its turret's VXL followed
by its barrel's when it has one (`GTGCANTUR.VXL`, then `GTGCANBARL.VXL`), or
by the only VXL it loads (`SAM.VXL`). It moves with the turret's recoil, not
with a barrel's own. For that, give the turret and the barrel a file each,
named by its own VXL. When the pack has both, the barrel recoils independently.
For pictures with more than 32 frames, the gun's counter advances the whole
gun or the separate turret by one bank per step. A separate barrel paired
with a turret always uses bank 0. A Gattling Cannon can therefore use more
than its VXL's two animation steps in a single gun picture. The building
under it draws as before.

The frames stream onto HD pages of their own (512 MiB at most) the way
`Picture=` frames do (`render::hd_voxel`, `render::picture_stream`). When the
pack has a `voxels` folder, the log names each drawn model it has no picture
for, with the file name it looked for. Not in the browser build.

## HD terrain

`render::hd_terrain` does for the ground what the HD art does for
buildings. With a pack, the tile atlas and the overlay atlas each make a
copy of their page at 2x resolution in the same layout
(`hd_terrain::RgbaTwin`), begun the first frame HD art draws: the pack's
picture where it has one, else the 1x picture doubled, with the 1x picture's
coverage. If any tile of the map has a 4x picture in `terrain` and `4x` fits
within the GPU's texture size limit, the tile atlas twin lazily promotes itself
to 4x (with 4x, 2x and 1x mip levels) while continuing to accept 2x tiles in
the same atlas; otherwise it stays 2x (downsampling any 4x tile cleanly to 2x).
The page draws 1x until every picture is on the copy. From then on,
while HD art draws, the tile and overlay draws read the copy in place of their
page; cell lighting, shadows and Z stay the draw's own. A copy past the GPU's texture limit is left out, and its page stays 1x.
A ground tile keeps its 1x outline at every zoom: the copy gives only the
colour, so tiles that meet at a corner leave no hole between them.

The pictures are in the pack's `terrain` folder: `<hash>.png`, either 2x or 4x
the tile's rectangle, the hash being FNV-1a 64 over the tile's width and
height (u16 little-endian) and the RGBA the engine colours it with.
`VERA20K_HD_DUMP_TERRAIN=<folder>` makes a map load
write every tile of its theater the pack lacks as `<hash>.rgba` (u16 width,
u16 height, RGBA) for an offline upscaler. Loading one map per theater
collects them all. Upscale each tile padded with copies of itself on the
isometric lattice, so tiles meet without seams. The pictures are read by
reader threads as the art's are, a few hundred at a time, and take their
place on the copy as they come back.

The overlay atlas's pictures take part the same way: smudges (craters,
scorch marks), ore, gems, walls, fences, rocks and the other overlays, and
trees and the other terrain objects (shadows stay native). Their pictures
share the pack folder and the hash. In the dump, every overlay frame and
every TerrainType of the theater is written as `<hash>.srgba`; pad those
with each sprite's own edge colours instead of the tile lattice. Beside them,
`manifest.tsv` names where each comes from: its hash, SHP file, frame,
palette file, category (`overlay`, `terrain`, `rubble` or `smudge`) and
theater, one line per hash, added to by every theater dumped.

## Ground materials

A 60x30 tile repeats every cell however far its picture is upscaled. A pack
with a `ground` folder draws the map's ground from seamless materials laid
over the whole map instead (`render::hd_ground`, `hd_ground.wgsl`), and the
tiles only say which material is where. The materials are placed by world
position and sampled at the window's resolution, so they stay sharp at every
zoom; below about 40% the original tiles take over. Where two materials meet,
the one that stands higher shows (grass blades over sand). Instances, Z, the
tiles' outline, map light and fog are the ordinary ground draw's. Water moves,
30 steps a second while some is on screen, by the machine's own clock.

- `plans_<name>.tsv`: one line for each tile, tab-separated: its hash (that of
  `terrain/<hash>.png`), `x`, `y`, `width` and `height` of its plan in
  `plans_<name>.png`, and up to four material names between commas. The
  fourth takes the weight the first three leave; after a `+` it instead
  grains the tile's own picture where that shows: by its light, not its
  colours, and faintly under `shallows`. Lines
  `!deep`, `!middle` and `!shallow`, a tab and `r,g,b` (0 to 1) set the
  water's colours. Of several lists, the one that knows the most tiles of the
  map is used.
- `plans_<name>.png` or lossless `plans_<name>.webp`: RGBA. R, G and B weigh the three materials, A is the
  shade over 2 (128 leaves the light alone). Weights that sum to less than 1
  leave the rest to the tile's own picture: kerbs, road paint, rocks. Three
  names are water. `sea`: the open sea covers that much of the ground.
  `shallows`: the tile's own picture of shallow water stays, and waves of
  that strength pass over it, with a thin wash near 0.3. `water`: the weight
  is a depth, 0 the beach and 1 the open sea, in the list's three colours.
The renderer loads up to two materials at a time. For more than eight
materials it starts at 1024×1024 to keep the texture array under 171 MiB.
The world scale stays the same.

- `<material>.png`: 2048x2048, seamless, 512x512 world pixels as the camera
  sees them; alpha is the height, for the edges between materials.
- `waves.png`: 1024x1024, seamless. R and G are the slopes of the sea along x
  and y, B its height (each over 6 deviations, around 0.5), A slow noise that
  varies the land.

A map loads only the materials its tiles name, on threads of their own, at
about 22 MB of video memory each; the tiles' pictures draw until they are in.
`VERA20K_HD_GROUND_TIME=<seconds>` holds the water still there; a capture with
`VERA20K_HD_CAPTURE_ZOOM` holds it at 0 unless this is `run`. Not in the
browser build.

## Object pictures

A pack's `objects/<hash>.png`, named as in `terrain` and sized at either 2x or
4x the sprite's rectangle, goes before
the picture there. On overlays, trees and other terrain objects, craters and
high bridges it brings its own outline: its alpha cuts it out, with soft
edges, where a `terrain` picture is cut out as the 1x one is. A new tree
need not have the old one's steps, only its rectangle. What stores its depth
(trees, rocks, signs, bridge spans) is cut at half cover instead, with no
soft edge: the depth of a faint pixel would keep out what is drawn there
next, its own shadow, the tree behind or the next span, and leave a line of
bare ground. With an `objects` folder these pictures and the tiles' also draw
zoomed out, as far as the ground materials do, from up to four smaller levels
averaged as light, like the original pages' own.

Objects, craters and high-bridge bodies whose file in `objects` is 4x pack into
a compact dedicated 4x page (`hd_terrain::OverlayHd4x`) with 1x source indices
and linear-light mipmaps, scanned and allocated lazily only when HD art is on
and 4x files exist for the map. Packs without 4x object files, and matches with
HD art off, allocate no 4x page and perform no header reads.

High bridges have pictures only this way; `VERA20K_HD_DUMP_TERRAIN` writes
theirs too (`bridge` and `bridge_shadow` in `manifest.tsv`).

## HD sidebar

The sidebar and bottom command bar use the original artwork automatically.
Sidebar size and game zoom together determine the displayed size. At 100%
the game adds a little local contrast. At 150% it draws the original
art directly, without filtering. At 200% and above the frame, buttons and
build icons blend 60% of the original pixel colour with 40% of the xBR
result. The original lettering stays intact. HD Radar has its own setting
and keeps its 3x terrain grid at 150% without filtering the bars.

Other fractional sizes use the next whole scale, up to 4x or the GPU's
texture limit. The game caches the filtered art until its scale or the active
pack changes. Zooming the battlefield with the mouse wheel leaves the bars alone.

With HD art on, a matching picture in the pack's `sidebar` folder replaces
the filtered piece. Each `<hash>.png` is 4x the original size. The game
resamples it to the draw scale. The hash comes from `hd_art::frame_hash` of
the original size and RGBA. Missing pictures keep the pack's 40% xBR fallback.
At 100% game zoom, the pack draws Normal at 2x and Large at 3x, then halves
them. Extra Large draws at 2x and shows the pixels directly.
`VERA20K_HD_DUMP_SIDEBAR=<folder>` writes each piece the pack lacks as
`<hash>.rgba` for an offline upscaler.

## HD interface

While HD art is on (`hd_switch::interface`, set once a frame) the interface
draws at the window's own pixels from HD pictures. Every page keeps its layout;
what the pack has no picture for goes through xBR from its own pixels.

- **Menus, loading screens, score pages and the start screen**
  (`render::hd_interface`). Their art lies on pages `render::chrome_atlas` packs
  for a window 600 pixels high. Each page gets an HD twin at the size the window
  shows it (1.8x at 1080 pixels): the pack's `interface/<hash>.png`, 4x the
  picture, the hash being `hd_art::frame_hash` of its size and RGBA, resampled
  once when the page is built or the window's height changes. A draw then reads
  the twin, one texel to a pixel (`batch_shader.wgsl` `fs_shell_hd`); drawn at
  another scale, a pixel is the mean of the texels under it. A page with a
  picture of more than 768 rows, such as the dropship loadout's backdrops, keeps
  its own pixels: it was not made for the original's windows. A menu waits for
  its first twins, a fraction of a second; a match does not. The shell also
  keeps all the window's colours, where the original shows the shell in 65,536
  (`render::shell_surface_present`).
- **The menus of a match** (Esc, Diplomacy, Game Controls and the rest) draw
  straight at the window's pixels at every Sidebar size, from a page of their own
  (`SidebarChromeAtlas::retarget_to_hd_shell`); the pictures around the dialog are
  the pack's `sidebar` ones. With an Options zoom above 100% they keep their own
  pixels, scaled as without HD art.
- **Text** in GAME.FNT drawn larger than native has smooth outlines
  (`render::text_engine::smooth`). The strokes of its Latin letters, figures,
  signs and accents have drawings (`text_engine/letters.tsv`), found by their
  pixels, so a font a mod changed keeps the mod's letters. The others, such as
  Chinese ones, are followed along the edge of their pixels, whose stairs become
  slopes and curves. Letters keep their size, weight and place; the flat tops of
  Latin ones go to whole window pixels. At its own size text stays as it was.
- **The menu movie** plays from `interface/<hash>.webm`, the hash being
  `hd_art::frame_hash` of 0, 0 and the whole `.bik` file: the same pictures at the
  same rate, larger, in the format of docs/en/webm-movies.md without sound. It
  decodes a few pictures ahead on a thread of its own.
- **The pointers, pips and markers** (`mouse.sha`, `pips.shp`, `pips2.shp`,
  `place.shp`, `wrench.shp`, `poweroff.shp`, `bombcurs.shp`) draw from an animated
  picture named the same way after their SHP: all its frames, a whole number of
  times its canvas (`render::interface_picture`). A mod's own `NAME.png` beside the
  SHP comes first. They are read again when HD art goes on or off.

A file a mod changed has another hash, so a pack never puts its picture of the
original in the place of the mod's.

`VERA20K_HD_DUMP_INTERFACE=<folder>` writes every picture of a page the pack
lacks as `<hash>.rgba` (u16 width, u16 height, RGBA) and a line for it in
`manifest.tsv`: hash, page, picture, width, height.
