"""RA2 game.exe's site key for a CloakGenerator= building
(FindBaseBuildingSite 0x004F03C0, 0x004F05F7..0x004F069F).

Run python -m tools.ra2_ai_oracle.cloak_site_key --check (or explicit
--write). Rust consumer: src/sim/ai_base_site_tests.rs
(ra2_cloak_generator_keys_sites_from_the_centre).

A 2x2 CloakGenerator= type is placed for a house whose plan centre is cell
(20, 20), whose reserved cells are the 3x3 square around it and whose
perimeter is the ring around that square, on a synthetic 64x64 map. The
house centre (House+0x53BC) is the row's cell centre. Recorded: the key
each perimeter cell of row y = 18 takes (cell, perimeter index, key at
0x004F06AB).
"""
from __future__ import annotations

import struct

from unicorn.x86_const import UC_X86_REG_ECX

from tools.native_oracle import OracleError, provenance
from tools.ra2_ai_oracle.emu import RULES_PTR, Emu, finish

FIND_SITE, KEY, KEY_TAKEN = 0x004F03C0, 0x004F0290, 0x004F06AB
ATEXIT, ADJACENT_INIT, MAP_LOOKUP, OCCUPANCY = 0x0078298A, 0x00491620, 0x00548070, 0x005686B0
GAME_MODE, MAP = 0x00A3D298, 0x008324E0
MAP_SIZE, CELL_SIZE, HOUSE_INDEX, FOUNDATION_2X2 = 64, 0x150, 2, 3
SQUARE = {(x, y) for x in range(19, 22) for y in range(19, 22)}
RING = sorted({(x + dx, y + dy) for (x, y) in SQUARE for dx in (-1, 0, 1) for dy in (-1, 0, 1)}
              - SQUARE)
CENTRES = ((20, 20), (5, 20))


def run(centre):
    e = Emu()
    e.hooks[ATEXIT] = lambda uc: e.ret(0, 0)
    e.call(ADJACENT_INIT)  # the adjacent-cell table 0x00851A70
    rules = e.alloc(0x1800)
    e.w32(RULES_PTR, rules)
    e.w32(GAME_MODE, 1)
    e.w32(rules + 0x10C8, 1)  # spacing
    house = e.alloc(0x15F90)
    e.w32(house + 0x30, HOUSE_INDEX)
    e.w16(house + 0x5640, 20)
    e.w16(house + 0x5642, 20)
    for i, value in enumerate((centre[0] * 256 + 128, centre[1] * 256 + 128, 0)):
        e.w32(house + 0x53BC + 4 * i, value)
    ring = e.alloc(4 * len(RING))
    for i, (x, y) in enumerate(RING):
        e.w16(ring + 4 * i, x)
        e.w16(ring + 4 * i + 2, y)
    e.w32(house + 0x5614, ring)
    e.w32(house + 0x5620, len(RING))
    kind, vtable, can_place = e.alloc(0x1400), e.alloc(0x200), e.code(b'\xc3')
    e.w32(kind, vtable)
    e.w32(vtable + 0xA8, can_place)
    e.w32(kind + 0xC78, FOUNDATION_2X2)
    e.w8(kind + 0x1361, 1)  # CloakGenerator=
    cells, off_map = e.alloc(MAP_SIZE * MAP_SIZE * CELL_SIZE), e.alloc(CELL_SIZE)
    for x, y in SQUARE:
        e.w32(cells + (y * MAP_SIZE + x) * CELL_SIZE + 0xDC, 1 << HOUSE_INDEX)

    def lookup(uc):
        if uc.reg_read(UC_X86_REG_ECX) != MAP:
            raise OracleError('a lookup off the map')
        x, y = struct.unpack('<hh', e.rb(e.arg(0), 4))
        inside = 0 <= x < MAP_SIZE and 0 <= y < MAP_SIZE
        e.ret(cells + (y * MAP_SIZE + x) * CELL_SIZE if inside else off_map, 1)
    e.hooks[MAP_LOOKUP] = lookup

    def occupancy(uc):
        x, y, w, h = struct.unpack('<iiii', e.rb(e.arg(0), 16))
        e.ret(int(0 <= x and 0 <= y and x + w <= MAP_SIZE and y + h <= MAP_SIZE), 2)
    e.hooks[OCCUPANCY] = occupancy

    def placeable(uc):
        x, y = struct.unpack('<hh', e.rb(e.arg(0), 4))
        e.ret(int(1 <= x and 1 <= y and x + 2 < MAP_SIZE and y + 2 < MAP_SIZE), 2)
    e.hooks[can_place] = placeable
    keys = []

    def key_taken(em):
        packed = em.r32(em.reg('esp') + 0x10)
        x, y = struct.unpack('<hh', struct.pack('<I', packed))
        if y == 18:
            keys.append([x, y, em.reg('edi'), (em.reg('ebx') ^ 0x80000000) - 0x80000000])
    e.probes[KEY_TAKEN] = key_taken
    answer = e.alloc(4)
    e.call(FIND_SITE, ecx=house, args=(answer, kind, KEY, 0xFFFFFFFF), context={'centre': list(centre)})
    first = {}
    for row in keys:  # a second pass repeats the first's keys
        first.setdefault(tuple(row[:2]), row)
    return dict(centre=list(centre), keys=sorted(first.values()))


def generate():
    return {'cases': [run(centre) for centre in CENTRES]}


if __name__ == '__main__':
    finish(generate, 'cloak_site_key', provenance=lambda: provenance(
        scope='RA2 game.exe FindBaseBuildingSite 0x004F03C0 for a CloakGenerator= type: the key of each '
              'perimeter cell of row 18 for a house centre at cell (20, 20) and at cell (5, 20)',
        assumptions=['x87 control word 0x0E7F; the adjacent-cell table 0x00851A70 from its initializer '
                     '0x00491620; game mode 1; [General] spacing 1',
                     'plan centre (20, 20) at House+0x5640; reserved 3x3 square at Cell+0xDC; perimeter '
                     'ring at House+0x5614/+0x5620; house centre at House+0x53BC'],
        substitutions=['MapClass::operator[] 0x00548070 answers synthetic 64x64 cells',
                       'CellRect::CheckOccupancy 0x005686B0 answers clear inside the map',
                       'BuildingType CanPlaceAt (vt+0xA8) answers placeable one cell inside the edges',
                       'atexit 0x0078298A returns'],
        entry_points={'FindBaseBuildingSite': FIND_SITE}))
