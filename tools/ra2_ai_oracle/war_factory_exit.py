"""RA2 game.exe's war factory exit Cell.

Run python -m tools.ra2_ai_oracle.war_factory_exit --check (or explicit
--write). Rust consumers: src/sim/movement/building_coordinate_tests.rs and
src/sim/movement/nav_list_tests.rs.

For three factory Locations (cell centres, one at cell (0, 0)):
- unload: BuildingClass::Mission_Unload's non-Drive arm
  (0x00449515..0x00449564) hands the product's Assign_Destination
  (vt+0x410) a Cell; GetCell (vt+0x1A0, 0x0041B320) is the original.
- arm: UnitClass::Assign_Destination's WeaponsFactory arm
  (0x00706601..0x007066E4) for a Unit on Move whose contact 0 is a
  WeaponsFactory= building, given destinations at Location + (4, 1) and
  (5, 1): whether it lets the order through (0x007066E7) or returns after
  listing it (0x007066AC).
"""
from __future__ import annotations

import struct

from tools.native_oracle import OracleError, provenance
from tools.ra2_ai_oracle.emu import Emu, finish

UNLOAD_BEGIN, UNLOAD_END = 0x00449515, 0x00449564
ARM_BEGIN, ARM_PASSES, ARM_RETURNS = 0x00706601, 0x007066E7, 0x007066AC
MAP_LOOKUP = 0x00548070          # MapClass::operator[](CellStruct const &)
BUILDING_VTABLE = 0x0079CBBC
RADIO, MISSION, BUILDING_TYPE, WEAPONS_FACTORY, LOCATION = 0xCC, 0x98, 0x418, 0x1357, 0x88
ASSIGN_DESTINATION = 0x410
ANCHORS = ((60, 70), (0, 0), (200, 3))
OFFSETS = ((4, 1), (5, 1))


def encode(x, y):
    return 0x40000000 | ((x & 0x3FFF) << 16) | (y & 0xFFFF)


def decode(pointer):
    return [(pointer >> 16) & 0x3FFF, pointer & 0xFFFF]


def machine():
    e = Emu()

    def lookup(uc):
        x, y = struct.unpack('<hh', e.rb(e.arg(0), 4))
        e.ret(encode(x, y), 1)
    e.hooks[MAP_LOOKUP] = lookup
    return e


def factory(e, anchor):
    """A WeaponsFactory= building at the anchor Cell's centre whose What_Am_I
    (vt+0x2C) answers Building."""
    vtable = e.alloc(0x800)
    e.w(vtable, e.rb(BUILDING_VTABLE, 0x600))
    e.w32(vtable + 0x2C, e.code(bytes.fromhex('b806000000c3')))
    building = e.alloc(0x800)
    e.w32(building, vtable)
    kind = e.alloc(0x2000)
    e.w8(kind + WEAPONS_FACTORY, 1)
    e.w32(building + BUILDING_TYPE, kind)
    for axis, cell in enumerate(anchor):
        e.w32(building + LOCATION + 4 * axis, cell * 256 + 128)
    return building


def unload(anchor):
    e = machine()
    building = factory(e, anchor)
    calls = []

    def assign(uc):
        calls.append(decode(e.arg(0)))
        e.ret(1, 2)
    stub = e.code(b'\xc2\x08\x00')
    e.hooks[stub] = assign
    vtable = e.alloc(0x800)
    e.w32(vtable + ASSIGN_DESTINATION, stub)
    product = e.alloc(0x800)
    e.w32(product, vtable)
    sp = e.stack_frame()
    e.w32(sp + 0x20, product)
    e.set_reg('ebp', building)
    e.run(UNLOAD_BEGIN, (UNLOAD_END,), context={'case': 'unload', 'anchor': list(anchor)})
    if len(calls) != 1:
        raise OracleError(f'one Assign_Destination expected, got {calls}')
    return calls[0]


def arm(anchor, offset):
    e = machine()
    unit = e.alloc(0x1000)
    slots = e.alloc(0x10)
    e.w32(unit + RADIO, slots)
    e.w32(unit + MISSION, 2)  # Move
    e.w32(slots, factory(e, anchor))
    e.stack_frame()
    e.set_reg('ebp', unit)
    e.set_reg('edi', encode(anchor[0] + offset[0], anchor[1] + offset[1]))
    e.set_reg('ebx', 1)
    end = e.run(ARM_BEGIN, (ARM_PASSES, ARM_RETURNS),
                context={'case': 'arm', 'anchor': list(anchor), 'offset': list(offset)})
    return 'passes' if end == ARM_PASSES else 'returns'


def generate():
    return {'cases': [
        {'anchor': list(anchor), 'unload': unload(anchor),
         'arm': [[list(offset), arm(anchor, offset)] for offset in OFFSETS]}
        for anchor in ANCHORS]}


if __name__ == '__main__':
    finish(generate, 'war_factory_exit', provenance=lambda: provenance(
        scope='RA2 game.exe war factory exit Cell: Mission_Unload non-Drive arm and Unit '
              'Assign_Destination WeaponsFactory arm, factory Location at three cell centres',
        assumptions=['interior blocks entered with the factory in EBP (unload) or the Unit in EBP, '
                     'its destination Cell in EDI (arm); the Unit is on Move (mission 2)',
                     'GetCell vt+0x1A0 is the original 0x0041B320'],
        substitutions=['MapClass::operator[] 0x00548070 answers an encoded Cell pointer',
                       "the building's What_Am_I (vt+0x2C) answers Building (6)",
                       "the product's Assign_Destination (vt+0x410) records its Cell"],
        entry_points={'Mission_Unload non-Drive arm': UNLOAD_BEGIN,
                      'Assign_Destination WeaponsFactory arm': ARM_BEGIN}))
