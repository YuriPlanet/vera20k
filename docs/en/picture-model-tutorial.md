# Tutorial: 3D models and HD pictures for units

[English](picture-model-tutorial.md) | [简体中文](../zh-CN/picture-model-tutorial.md)

Besides the original SHP and VXL files, VERA20k draws two ordinary formats:

- **Pictures**: PNG or APNG in place of an SHP. For infantry, buildings, animations,
  SHP vehicles, terrain objects and more.
- **3D models**: binary glTF (`.glb`) in place of a VXL and its HVA. For tanks,
  aircraft and other units that are voxels in the original.

Both can be sharper than the game's own resolution (2x, 4x), so they stay sharp when you
zoom in with the mouse wheel.

This tutorial walks through two small examples. The full rules (every key, every file,
the edge cases) are in [picture-model-art.md](picture-model-art.md).

## 1. One switch: what the art section says

In an art section of `artmd.ini`:

- With `Picture=`, the section uses that picture and **never reads its SHP**.
- With `Model=`, the section uses that model and **never reads its VXL or HVA**.
- With neither, nothing changes.

There is no player option. Online, the art is checked like the rules: **every player
needs the same files**, or they can't join the same match. (For art that only you see
and others need not install, use [HD art](hd-art.md) instead.)

## 2. Make a mod

The files go in a mod's folder, as an SHP would:

1. In the game, open **Options → Mods → Add Mod → Make Your Own** to make a mod with the
   original game's files in it, such as `Mods/MyArt`. It already holds an `artmd.ini`.
2. Put the `.png` and `.glb` files you make below directly in `Mods/MyArt/` (not in a
   subfolder), or pack them into an archive such as `expandmd50.mix`.
3. Edit `Mods/MyArt/artmd.ini` and pick the mod.

> A mod's `artmd.ini` replaces the whole original file, so edit a complete copy. Don't
> write a file with only your sections.

## 3. Example one: a 3D model for the Grizzly tank

### 3.1 The quickest start: export the original VXL as a model

The `asset` tool in the engine's source turns an existing VXL into a `.glb` and works out
the `ModelSize=` that fits:

```sh
python3 -m tools.cargo_run -- run --release --bin asset -- \
  export-model GTNK --out ~/my-art
```

This writes `~/my-art/model/GTNK.glb` and `GTNK.mask.png` (the house-colour mask). The
`model_size` field of the JSON it prints is the suggested `ModelSize=` (`247` for the
Grizzly). Open the model in Blender (**File → Import → glTF 2.0**) to see how its nodes
are laid out, then change it or build your own.

> Files exported from the original art are for your own use. Don't publish them.

### 3.2 What a model needs

| Need | Detail |
|---|---|
| Format | `.glb` (Blender: **Export → glTF 2.0**, format *glTF Binary*). No Draco or meshopt compression, KTX2 textures, skins or morph targets. At most 64 MiB. |
| Node names | `body` (required), `turret`, `barrel`, and optionally `shadow` (its own shadow mesh; without it the `body` casts the shadow). Several turrets are `turret1`, `turret2`, ... In Blender these are the object names. Keep the three side by side, not parented to each other. |
| Facing | The front points forward. In Blender the front faces **-Y** (towards you in Front view) and +Z is up. The exporter turns this into glTF's +Y up and +Z forward. |
| Origin | The point the unit stands on (the middle of its underside). |
| Turret | Model `turret` and `barrel` as `TUR.VXL` and `BARL.VXL` are made: seen from above, the turret's turning axis is on the origin; keep their height. How far forward the axis sits on the hull goes in the unit's `TurretOffset=`, in leptons like `ModelSize=` (the distance ÷ the `body`'s length × `ModelSize=`). The game moves the turret that far forward and turns it about that line; the barrel pitches about the turret's pivot. A turret modelled where it sits on the hull is moved forward twice and swings around instead of turning in place. |
| Size | The model's own units don't matter. The game scales the model so the `body`'s front-to-back length is `ModelSize=` leptons (256 per cell), and the rest by the same factor. |
| Materials | The base colour texture or colour, the normal texture, emissive (emissive parts ignore light) and the alpha mode are read. Metallic and roughness are ignored; light follows the original voxel rules. |

### 3.3 House colour

Put `GTNK.mask.png` beside the model, in the base colour texture's UV space:

- Red 128 or more: drawn in the owner's house colour, the shade taken from the
  brightness there, so paint those parts grey.
- Green 128 or more: not changed by light (lamps, glowing parts).

Without a mask the model has no house colour. `GTNK.texture.png` and `GTNK.normals.png`
beside it replace the model's own base colour and normal textures, so you can change a
texture without exporting the model again.

### 3.4 Declare it in artmd.ini

```ini
[GTNK]
Voxel=yes          ; already there; Model= only works with Voxel=yes
Model=GTNK.glb
ModelSize=247      ; the body's length in leptons, 1 to 1536
```

The turret and barrel need no keys of their own: the game finds them in the same `.glb`
by node name. Build one in a match to see it.

### 3.5 Animation (optional)

Animations stand in for HVA frames. The steps below use Blender: split the moving pieces
into objects of their own, parent them, and keyframe the objects themselves. Don't use an
armature, vertex weights or shape keys.

#### 3.5.1 Build the hierarchy

```
body              the hull
├── wheel_L1      child piece
├── wheel_R1
└── radar_pivot   an Empty as the pivot
    └── radar_dish
turret            the turret, beside body
└── gatling       child piece
barrel            the barrel, beside body
```

1. Split a piece: Tab into Edit Mode, select the piece, `P` → Selection.
2. Set its pivot: select the vertices at the pivot, `Shift+S` → Cursor to Selected; back
   in Object Mode, Object → Set Origin → Origin to 3D Cursor. Or put an Empty at the
   pivot, parent the piece to it and keyframe the Empty.
3. Name them: in the Outliner, rename the objects `body`, `turret` and `barrel`, without
   a suffix such as `.001`. Give child pieces other names.
4. Parent: select the child, then Shift-select the parent, `Ctrl+P` → Object (Keep
   Transform).
5. Don't parent `body`, `turret` and `barrel` to each other.

#### 3.5.2 Keyframe

1. Set the timeline to the animation's frames. For 8 frames: Start = 1, End = 8.
2. Select an object and press `I` to key its location, rotation and scale. Key every
   animated object on the first and the last frame (here frames 1 and 8).
3. Put the normal pose on frame 1.
4. In a loop, don't repeat frame 1 at the end. A wheel turning once in 8 frames: 0° on
   frame 1, 315° on frame 8.
5. For a piece that turns at a steady speed, select its keys and press `T` → Linear.

#### 3.5.3 Give each part its animation

A part takes the animation of its own name (`body`, `turret`, `barrel1`, ..., any case),
else the first animation not named for a part. The child objects under a part take the
part's animation.

- Driving animation only (`body`): when exporting, set Animation Mode to **Scene** and
  turn off **Split Animation by Object**.
- Firing animation (`turret`), or separate animations for `body` and `turret`:
  1. In the NLA editor, click **Push Down** on each animated object.
  2. Double-click the tracks to rename them: every track of an object under `turret` is
     `turret`, and any under `body` is `body`. (For a firing-only animation, name the
     tracks `turret` and leave no unnamed clip, or `body` falls back to it and blocks
     firing playback once the unit moves.)
  3. When exporting, set Animation Mode to **Actions** and Bake & Merge → Merge
     Animation to **NLA Track Names** (Blender 4.2 and 4.3 don't have this option;
     skip it there).

#### 3.5.4 When it plays

| Animation | Playback |
|---|---|
| `body` | One frame every `WalkRate` frames (default 1) while the unit moves; one every `IdleRate` frames (default 0) while it stands, and with `IdleRate=0` it stays on its frame. Both keys go in the unit's `rulesmd.ini` section. |
| `turret` | While `body` is on frame 0 (Blender's frame 1): one frame per game frame while it fires and reloads (a Gattling unit: while its rate is above 0), staying on its frame when firing stops. Otherwise: the `body`'s frame. |
| `barrel` | The `body`'s frame. |
| Shadow | Frame 0 (Blender's frame 1). |

Pick one of the two:

- Pieces that move while driving (wheels, radar): put them in `body`.
- Pieces that move while firing: make them children of `turret`, put them in `turret`,
  and give `body` no animation.

#### 3.5.5 Export

**File → Export → glTF 2.0**:

| Where | Setting |
|---|---|
| Format | glTF Binary (.glb) |
| Include → Limit to | Selected Objects on; select only the pieces and Empties |
| Transform | +Y Up on |
| Data → Shape Keys | off |
| Data → Skinning | off |
| Compression under Data (Compression, or Draco Compression and Meshopt Compression) | off |
| Animation | on; Animation Mode as in 3.5.3 |
| Animation → Bake & Merge → Split Animation by Object (in Blender 4.2 and 4.3, directly under Animation) | off in Scene mode |
| Animation → Sampling Animations | on, Sampling Rate = 1 |
| Animation → Rest & Ranges → Use Current Frame as Object Rest Transformations | off |

#### 3.5.6 An animation already made with an armature

The pieces must follow bones by `Ctrl+P` → Bone, not by vertex weights. Before
exporting:

1. Put `body`, `turret` and `barrel` in their normal pose. If one is parented to a bone,
   select it and press `Alt+P` → Clear and Keep Transformation. Don't keyframe them.
2. Select the other pieces (not `body`, `turret` or `barrel`), Object → Animation →
   **Bake Action**: set the frame range to the animation's, turn on Visual Keying, Clear
   Constraints (Clear Local Constraints from Blender 5.2) and Clear Parents, and set Bake
   Data to Object.
3. Delete the armature.
4. Parent the baked pieces under `body`, `turret` and `barrel` again: `Ctrl+P` → Object.
5. Give each part its animation as in 3.5.3.

## 4. Example two: an HD picture for the GI

### 4.1 Export the original SHP first, for its frame layout

A picture's **frame numbers are the SHP's**: standing, walking, firing, dying... each
frame stays where it was, and `Sequence=`, `Start=` and the other keys work as before.
So the safe way is to export the original and redraw it frame by frame:

```sh
python3 -m tools.cargo_run -- run --release --bin asset -- \
  export-picture GI --scale 2 --out ~/my-art
```

This writes `~/my-art/picture/GI.png` (an APNG, one frame per SHP frame, shadow frames
included) and `GI.mask.png`. `--scale 2` makes each pixel 2x2, a 2x canvas to redraw on.

### 4.2 What a picture needs

| Need | Detail |
|---|---|
| Format | An APNG with one frame per SHP frame, as many as the original SHP (with shadows, the back half are the shadow frames). A single frame can be a plain PNG. Transparent background (RGBA). |
| Size | Each frame's canvas is the game's canvas times a whole number (1x, 2x, 4x...). |
| Mask | `GI.mask.png` beside it, the same size and frame count: red 128 or more is house colour, green 128 or more is not changed by light. |
| Timing | The APNG's frame delays are ignored; the INI still sets the pace. |

### 4.3 Declare it in artmd.ini

```ini
[GI]
Picture=GI.png
PictureSize=78,66   ; the canvas in the game (the SHP's); a 2x frame is 156x132
```

`PictureSize=` is the size **in the game**, not the size of the image file. Without it
the picture counts as 1x. `asset info GI.SHP` shows the SHP's canvas (so does `canvas` in
`export-picture`'s output).

### 4.4 Buildings

Buildings work the same way: `Picture=` goes in the building's art section. Once that
section declares `Picture=`, its `Buildup=`, `BibShape=` and war factory door art are also
looked up as `.png` files of the same names (such as `GTPOWRMK.png`), at its
`PictureSize=`.

## 5. The build icon too

```ini
[GTNK]
CameoPicture=gtnkicon.png      ; 60x48, or a whole multiple of it
AltCameoPicture=gtnkuico.png   ; the promoted icon, optional
```

These go in the art section Ares reads `CameoPCX=` from.

## 6. If something is wrong

- A file that is missing, can't be read, or has the wrong frame count or size is **shown
  on screen once the match loads**: the section, the file and why (the first three; the
  log lists the rest).
- `Model=` without `ModelSize=`, or out of range: the section goes back to its VXL.
- A broken model, or one without a `body` node: the unit draws nothing (as a missing VXL).
- A picture that doesn't fit: the section draws nothing.
- Can't join a room online: the other player's files differ from yours. Everyone needs
  the same version of the mod.

## 7. Where else it works

The same `Picture=` / `Model=` also work for animations and effects, SHP vehicles,
projectiles (voxel projectiles take `Model=`), voxel building turrets, debris, walls, ore,
trees, craters, particles, light maps and terrain tiles (`PictureFileName=`). Interface
art such as the cursor and health bars only needs a `NAME.png` beside the SHP of the same
name. See [picture-model-art.md](picture-model-art.md#keys) for each one.
