# SHP building turrets

A building turret is a voxel model when its type sets `TurretAnimIsVoxel=yes`.
Without that key, `TurretAnim=` names an ordinary animation with 32 facing
frames, shown in the building's animation slot 9. This is original `gamemd`
behavior; no retail building uses it, so only mods and maps reach it.

```ini
[SOMEBASE]                    ; rules: a BuildingType
Turret=yes
TurretAnim=SOMETUR            ; a name from [Animations]
TurretAnimDamaged=SOMETURD    ; optional; the normal name when left out
TurretAnimX=0                 ; pixel offsets from the building's draw origin
TurretAnimY=0
TurretAnimZAdjust=-15
TurretAnimYSort=0
```

All of these are read from the building's rules section. `TurretAnim` in the art
file is not read. A name that is not listed in `[Animations]`, or whose SHP no
archive holds, leaves the building without a turret picture.

## Frame order

Without Phobos, the animation does not play. Every frame the building writes the frame for its heading into it and stops its frame step. With `bucket` the 32-step heading (0 = north, 8 = east, 16 = south, 24 = west):

```
frame = (28 - bucket) & 31
```

So frame 0 points north-west (straight up on screen) and the ring runs
counter-clockwise: 28 is north, 20 east, 12 south, 4 west. Shadow frames, if the
SHP has them, follow the 32 facing frames.

## Phobos frame blocks

With Phobos on, six BuildingType keys split the heading ring into up to four
animation blocks. The SHP must lay the blocks out in this order, with 32 frames
per heading in each block:

1. idle
2. low-power idle
3. firing
4. low-power firing

```ini
[SOMEBASE]
TurretAnim.IdleFrames=1              ; idle frames per heading; default 1
TurretAnim.LowPowerIdleFrames=0      ; default 0
TurretAnim.FiringFrames=0            ; default 0
TurretAnim.LowPowerFiringFrames=0    ; default 0
TurretAnim.IdleRate=1                ; game frames between idle frames; default 1
TurretAnim.FiringRate=1              ; game frames between firing frames; default 1
```

A block with zero frames adds no frames and is skipped. A zero
`LowPowerIdleFrames` falls back to the normal idle block; a zero
`FiringFrames` means an attack starts no firing animation at high power. For a
heading's facing index (`(28 - bucket) & 31`, as above) and the selected
block's frame count, the SHP frame is:

```
frame = block_start + facing * frames_in_block + block_frame
```

The block starts are cumulative: idle at 0, low-power idle after
`32 * IdleFrames`, firing after `32 * (IdleFrames + LowPowerIdleFrames)`, and
low-power firing after all three preceding blocks. The idle block advances only
when it has more than one frame; the firing block advances every rate tick.
Rates below one are treated as one game frame.

Firing starts when the building attacks and its weapon reaches the fire check,
before the native `FireAt` call. A weapon blocked by its delay-fire timer still
cycles the firing frames, so setting `FiringFrames` to the delay length produces
a pre-fire animation. The firing block returns to idle after its last frame.

Low power means the building's Stuff flag is off or the building is offline. A
running firing block uses `LowPowerFiringFrames` while low power lasts; when
that block is zero it falls back to the low-power idle block, or to the normal
idle block when that is also zero.

## Native sites

- `BuildingTypeClass::ReadINI` `0x00464450..0x00464647` reads the stock
  `TurretAnim`, `TurretAnimDamaged`, `TurretAnimX`, `TurretAnimY`,
  `TurretAnimZAdjust`, `TurretAnimYSort` and `TurretAnimIsVoxel` keys from the
  rules INI.
- Phobos `BuildingTypeExt::ExtData::LoadFromINIFile` reads the six
  `TurretAnim.*` block and rate keys.
- Grand_Opening `0x00446580..0x004466D5` builds the slot-9 animation the first
  time a building opens, for a building that has a turret and is not
  `TurretAnimIsVoxel`.
- The frame comes from the table at `0x007F4890`, written at `0x004466BE`
  (Grand_Opening), `0x0045127F` (every frame) and `0x0044FE10` (map load).
- With Phobos, `0x00451242` hands the every-frame write to
  `BuildingExt::GetTurretFrame`; `0x0044B6C7` starts the firing block just
  before `FireAt` at `0x0044B6D0`.

In VERA20K the row is `rules::art_data::building_turret_anim_config`, the
opening is `sim::building_art::open_turret_anim`, the frame write is
`sim::building_art::aim_building_turret_anim` and the firing start is
`sim::building_art::begin_building_turret_anim_firing`. The six Phobos fields
live on `rules::object_type::ObjectType`.

## Not done

- `TurretAnimGarrisoned=` is not read; a garrisoned building keeps its normal
  turret animation.
- The map-load write is not a separate step; the every-frame write sets the same
  frame on the first game frame.
- Phobos saves its turret-animation phase. VERA keeps it as a draw cache outside
  the save layout, so a save loaded during a firing block restarts at the idle
  block. Trigger: saving and loading mid-fire; effect: the firing cycle restarts;
  no gameplay decision reads this state.
