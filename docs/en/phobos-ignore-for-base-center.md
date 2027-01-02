# IgnoreForBaseCenter

`[TechnoType] IgnoreForBaseCenter=` excludes a techno type from the House
base-centre calculations. It is a boolean with constructor default `no`
(Phobos `Ext/TechnoType/Body.cpp:810`, declaration `Body.h:77`, constructor
`:515`).

```ini
[BuildingTypes]
[FAKEYARD]
IgnoreForBaseCenter=yes
```

Two consumers use the flag:

- `HouseClass::RecalcCenter` (`0x4FD1CD` / `0x4FD463`, skipped by
  `Ext/House/Hooks.cpp:94-105`): a building with the flag is skipped like an
  illegal coordinate in both passes of `RecalculateBase` (`0x004FD150`), leaving
  both the weighted centre numerator and its cost denominator.
- `DisplayClass::ComputeStartPosition` (`0x4AC534`, skipped by
  `Ext/House/Hooks.cpp:111-120`): a starting techno with the flag is left out of
  the opening-view sum and count, so an ignored starting unit leaves the
  base/fallback coordinate in place.

With the Phobos switch off, or for a type that does not set the key, the
default `no` keeps the original calculations.

## Where VERA20K owns it

- `rules::object_type::ObjectType::phobos_ignore_for_base_center`, read from
  every TechnoType section.
- `sim::world::house_base::recalculate_house_base_geometry` filters flagged
  buildings out of the projection list, so both the weighted centre and radius
  pass see the same admitted list.
- `sim::world::camera_home::opening_view_on_player_technos` skips flagged
  starting technos before summing and counting.
- The key enters the rules digest through the
  `phobos-ignore-for-base-center-v1` part only when Phobos plays and at least
  one type sets it.
