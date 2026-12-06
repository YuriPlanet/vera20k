"""Native references for VERA's [General] AINearestEnemy= distances.

Run python -m tools.ai_nearest_enemy_oracle --check (or explicit --write).
Rust consumer: src/sim/house_strategy_tests.rs
(ai_nearest_enemy_distances_match_the_intended_native_search).

AINearestEnemy= is a VERA improvement: gamemd's HouseClass::AI_Building_Strategy
(0x004FD500) means to send a computer at its nearest enemy, but three reads
take the searching house's own centre where they mean the candidate's. The
search runs from entry to 0x004FD723 with those three instructions reading
the candidate (ESI) instead (0x004FD63A, 0x004FD649, 0x004FD651); all else
is native: the empty-cell compare 0x0050E470, CellClass vt+0x48
(0x00480A30, ground height from Level +0x11B and slope +0x11C),
Sqrt_Approx 0x004CAC40 and ftol 0x007C5F00. Each house is [primary cell
(+0x5490), alternate cell (+0x5494), passive, defeated]; recorded are each
candidate's distance at 0x004FD6F6 and the house UpdateAngerNodes
(0x00504790) is given. cell_10_10_heights: vt+0x48's z for cell (10, 10)
at [Level, slope].
"""
from __future__ import annotations

from pathlib import Path
import struct

from unicorn import Uc, UC_ARCH_X86, UC_MODE_32, UC_HOOK_CODE
from unicorn.x86_const import (UC_X86_REG_EAX, UC_X86_REG_ECX, UC_X86_REG_EIP, UC_X86_REG_ESI,
                               UC_X86_REG_ESP, UC_X86_REG_FPCW)

from tools.native_oracle import (RET_MAGIC, STACK_BASE, STACK_SIZE, finish_vectors, load_image,
                                 provenance, run_checked)

SEARCH, SEARCH_END, DISTANCE, ANGER = 0x004FD500, 0x004FD723, 0x004FD6F6, 0x00504790
CELL_CENTRE, GET_CELL = 0x00480A30, 0x005657A0
HOUSES_ITEMS, HOUSES_COUNT, GAME_MODE, LEVEL_HEIGHT = 0x00A8022C, 0x00A80238, 0x00A8B238, 0x0089E7C0
CANDIDATE_READS = {0x004FD63A: bytes.fromhex('8d8e94540000'),  # LEA ECX,[ESI+0x5494]
                   0x004FD649: bytes.fromhex('8b8690540000'),  # MOV EAX,[ESI+0x5490]
                   0x004FD651: bytes.fromhex('8b8694540000')}  # MOV EAX,[ESI+0x5494]
HEAP = 0x40000000
ENTRY_FPCW = 0x027F


def house(primary, alternate=None, passive=False, defeated=False):
    return [primary, alternate, passive, defeated]


CASES = [
    ('nearest_flat', 0, [house([10, 10]), house([60, 60]), house([20, 15]), house([11, 40])], []),
    ('ally_not_excluded_by_native_first_on_tie', 1,
     [house([30, 30]), house([40, 40]), house([50, 50])], []),
    ('passive_defeated_skipped', 0, [house([10, 10]), house([11, 10], passive=True),
                                     house([12, 10], defeated=True), house([90, 90])], []),
    ('alternate_wins_over_primary', 0, [house([10, 10]), house([12, 10], [80, 80]), house([40, 10])], []),
    ('own_alternate_used', 0, [house([10, 10], [70, 70]), house([12, 10]), house([72, 70])], []),
    ('peer_without_centre_empty_coord', 0, [house([5, 5]), house([9, 9]), house(None)], []),
    ('own_without_centre_no_search', 0, [house(None), house([6, 6])], []),
    ('height_breaks_planar_tie', 0, [house([50, 50]), house([60, 50]), house([50, 60])], [[60, 50, 4, 0]]),
    ('height_and_slope', 0, [house([50, 50]), house([53, 54]), house([54, 53])],
     [[50, 50, 2, 0], [53, 54, 5, 3], [54, 53, 0, 0]]),
    ('own_height', 0, [house([50, 50]), house([52, 50]), house([50, 52])], [[50, 50, 8, 0], [50, 52, 8, 0]]),
    ('mirror_tie_first_index', 0, [house([50, 50]), house([70, 50]), house([30, 50]), house([50, 70])], []),
    ('truncation_tie', 0, [house([0, 1]), house([150, 151]), house([151, 150]), house([212, 2])], []),
]
# [Level, slope]: flat, each slope family (1-4, 5-8, 9-16, 17-20), and two levels.
HEIGHTS = [[0, 0], [0, 1], [0, 5], [0, 9], [0, 17], [1, 0], [4, 9]]


class Machine:
    def __init__(self, candidate_reads):
        self.uc = uc = Uc(UC_ARCH_X86, UC_MODE_32)
        load_image(uc)
        if candidate_reads:
            for address, code in CANDIDATE_READS.items():
                uc.mem_write(address, code)
        uc.mem_map(STACK_BASE, STACK_SIZE)
        uc.mem_map(HEAP, 0x1000000)
        uc.mem_map(RET_MAGIC, 0x1000)
        uc.mem_write(LEVEL_HEIGHT, struct.pack('<i', 104))
        self.brk = HEAP
        self.hooks, self.probes = {}, {}
        uc.hook_add(UC_HOOK_CODE, self._code)

    def _code(self, uc, address, size, _):
        if address in self.hooks:
            self.hooks[address](uc)
        elif address in self.probes:
            self.probes[address](uc)

    def alloc(self, size):
        self.brk = (self.brk + 15) & ~15
        pointer = self.brk
        self.brk += size
        return pointer

    def w(self, address, fmt, *values):
        self.uc.mem_write(address, struct.pack(fmt, *values))

    def r32(self, address):
        return struct.unpack('<I', self.uc.mem_read(address, 4))[0]

    def call(self, function, ecx, args, end, context):
        sp = STACK_BASE + STACK_SIZE - 0x1000
        self.w(sp, '<I' + 'I' * len(args), RET_MAGIC, *args)
        self.uc.reg_write(UC_X86_REG_ESP, sp)
        self.uc.reg_write(UC_X86_REG_ECX, ecx)
        self.uc.reg_write(UC_X86_REG_FPCW, ENTRY_FPCW)
        run_checked(self.uc, function, end, context=context)

    def cell(self, vtable, x, y, level, slope):
        pointer = self.alloc(0x200)
        self.w(pointer, '<I', vtable)
        self.w(pointer + 0x24, '<hh', x, y)
        self.w(pointer + 0x11B, '<BB', level, slope)
        return pointer


def search(name, own, houses, ground):
    m = Machine(candidate_reads=True)
    m.w(GAME_MODE, '<I', 1)
    vtable = m.alloc(0x400)
    m.w(vtable + 0x48, '<I', CELL_CENTRE)
    levels = {(x, y): (level, slope) for x, y, level, slope in ground}
    cells = {}

    def get_cell(uc):
        sp = uc.reg_read(UC_X86_REG_ESP)
        back, at = struct.unpack('<II', uc.mem_read(sp, 8))
        x, y = struct.unpack('<hh', uc.mem_read(at, 4))
        if (x, y) not in cells:
            cells[(x, y)] = m.cell(vtable, x, y, *levels.get((x, y), (0, 0)))
        uc.reg_write(UC_X86_REG_EAX, cells[(x, y)])
        uc.reg_write(UC_X86_REG_ESP, sp + 8)
        uc.reg_write(UC_X86_REG_EIP, back)
    m.hooks[GET_CELL] = get_cell
    pointers = []
    for primary, alternate, passive, defeated in houses:
        pointer, house_type = m.alloc(0x5800), m.alloc(0x400)
        m.w(pointer + 0x34, '<I', house_type)
        m.w(house_type + 0x1A6, '<B', int(passive))
        m.w(pointer + 0x1F5, '<B', int(defeated))
        m.w(pointer + 0x5490, '<hh', *(primary or (0, 0)))
        m.w(pointer + 0x5494, '<hh', *(alternate or (0, 0)))
        m.w(pointer + 0x5640, '<I', 0xFFFFFFFF)  # enemy-search timer expired
        m.w(pointer + 0x5600, '<I', 0xFFFFFFFF)  # no enemy
        pointers.append(pointer)
    items = m.alloc(4 * len(pointers))
    m.w(items, '<' + 'I' * len(pointers), *pointers)
    m.w(HOUSES_ITEMS, '<I', items)
    m.w(HOUSES_COUNT, '<I', len(pointers))
    distances, angered = [], []
    m.probes[DISTANCE] = lambda uc: distances.append(
        [pointers.index(uc.reg_read(UC_X86_REG_ESI)),
         struct.unpack('<i', struct.pack('<I', uc.reg_read(UC_X86_REG_EAX)))[0]])

    def anger(uc):
        sp = uc.reg_read(UC_X86_REG_ESP)
        back, _, peer = struct.unpack('<IiI', uc.mem_read(sp, 12))
        angered.append(pointers.index(peer))
        uc.reg_write(UC_X86_REG_ESP, sp + 12)
        uc.reg_write(UC_X86_REG_EIP, back)
    m.hooks[ANGER] = anger
    m.call(SEARCH, pointers[own], (), SEARCH_END, {'case': name})
    return dict(name=name, own=own, houses=houses, ground=ground, distances=distances,
                enemy=angered[0] if angered else None)


def cell_height(level, slope):
    m = Machine(candidate_reads=False)
    vtable = m.alloc(0x400)
    cell = m.cell(vtable, 10, 10, level, slope)
    out = m.alloc(12)
    m.call(CELL_CENTRE, cell, (out,), RET_MAGIC, {'level': level, 'slope': slope})
    return [level, slope, struct.unpack('<i', m.uc.mem_read(out + 8, 4))[0]]


def generate():
    return {'cell_10_10_heights': [cell_height(*row) for row in HEIGHTS],
            'cases': [search(*case) for case in CASES]}


if __name__ == '__main__':
    finish_vectors(generate, Path(__file__).with_suffix('.json'),
                   source_paths={'producer': Path(__file__)},
                   provenance=lambda: provenance(
                       scope='VERA [General] AINearestEnemy= distances: gamemd HouseClass::AI_Building_Strategy '
                             '0x004FD500 run to 0x004FD723 with the three own-centre reads taken from the '
                             'candidate, the search the original means; and CellClass vt+0x48 0x00480A30 of '
                             'cell (10, 10) per level and slope',
                       assumptions=['x87 control word 0x027F at entry; ftol 0x007C5F00 sets 0x0E7F',
                                    'game mode [0x00A8B238] = 1; enemy-search timer expired; no enemy '
                                    '(+0x5600 = -1)',
                                    'LevelHeight [0x0089E7C0] = 104',
                                    'passive = HouseType+0x1A6, defeated = House+0x1F5'],
                       substitutions=['0x004FD63A, 0x004FD649 and 0x004FD651 read the candidate (ESI) in place '
                                      'of the searcher (EBX): the intended search, not the shipped one',
                                      'MapClass::GetCell 0x005657A0 answers a synthetic CellClass (vt+0x48 = '
                                      '0x00480A30) with the case\'s Level (+0x11B) and slope (+0x11C)',
                                      'UpdateAngerNodes 0x00504790: recorded and returned'],
                       entry_points={'AI_Building_Strategy': SEARCH, 'CellClass Get_Center_Coords': CELL_CENTRE}))
