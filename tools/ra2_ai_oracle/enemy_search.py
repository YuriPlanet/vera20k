"""RA2 game.exe's computer enemy search (HouseClass 0x004E8990).

Run python -m tools.ra2_ai_oracle.enemy_search --check (or explicit
--write). Rust consumer: src/sim/house_strategy_tests.rs
(ra2_center_distances_match_native_execution,
ra2_enemy_search_matches_native_execution).

AI_Building_Strategy runs from entry to 0x004E8AFC with every house's
enemy-search timer expired and no enemy. Each house is [centre, passive,
defeated]: its centre (House+0x53BC, x/y/z leptons; null = never written,
which reads the empty coordinate), HouseType+0x1A6 and House+0x13D.
Recorded: each candidate's distance at 0x004E8ACF, in candidate order, and
the house UpdateAngerNodes (0x004EEBA0) is given.
"""
from __future__ import annotations

from unicorn.x86_const import UC_X86_REG_EIP, UC_X86_REG_ESP

from tools.native_oracle import OracleError, provenance
from tools.ra2_ai_oracle.emu import Emu, finish

SEARCH, SEARCH_END, DISTANCE, ANGER = 0x004E8990, 0x004E8AFC, 0x004E8ACF, 0x004EEBA0
HOUSES_ITEMS, HOUSES_COUNT, GAME_MODE, EMPTY = 0x00A3229C, 0x00A322A8, 0x00A3D298, 0x00A40F48


def centre(x, y):
    return [x * 256 + 128, y * 256 + 128, 0]


def house(coord, passive=False, defeated=False):
    return [coord, passive, defeated]


CASES = [
    ('nearest_of_three', 0, [house(centre(10, 10)), house(centre(60, 60)), house(centre(20, 15)),
                             house(centre(11, 40))]),
    ('ally_not_excluded_first_on_tie', 1, [house(centre(30, 30)), house(centre(40, 40)),
                                           house(centre(50, 50))]),
    ('passive_and_defeated_skipped', 0, [house(centre(10, 10)), house(centre(11, 10), passive=True),
                                         house(centre(12, 10), defeated=True), house(centre(90, 90))]),
    ('peer_without_center_reads_empty_coord', 0, [house(centre(5, 5)), house(centre(6, 6)), house(None)]),
    ('own_without_center_no_search', 0, [house(None), house(centre(6, 6))]),
    ('mirror_tie_first_index_wins', 0, [house(centre(50, 50)), house(centre(70, 50)),
                                        house(centre(30, 50)), house(centre(50, 70))]),
    ('truncation_tie_different_squares', 0, [house(centre(0, 0)), house(centre(150, 151)),
                                             house(centre(151, 150)), house(centre(212, 1))]),
    ('own_center_cell_0_0_is_not_empty', 0, [house(centre(0, 0)), house(centre(3, 4))]),
    ('only_self', 0, [house(centre(5, 5))]),
    ('raw_leptons_z', 0, [house([1000, 1000, 0]), house([1000, 1300, 400]), house([1500, 1000, 0]),
                          house([1000, 1499, 0])]),
    ('sqrt_approx_boundary', 0, [house([128, 128, 0]), house([46340, 46340, 0]),
                                 house([65535, 0, 0]), house([65534, 1, 0])]),
    ('farther_square_first_ties_and_wins', 0, [house([1000, 1000, 0]), house([51000, 1001, 0]),
                                               house([51000, 1000, 0])]),
] + [
    (f'one_peer_{k}', 0, [house([70000, 70000, 0]), house(peer)])
    for k, peer in enumerate(([68324, 105799, -1732], [118104, 39800, 0], [69764, 58114, 0],
                              [69919, 97756, -1150], [69838, 45338, 783], [70317, 54506, 1908]))
]


def run(name, own, houses):
    e = Emu()
    e.w32(GAME_MODE, 1)
    empty = [e.ri32(EMPTY + 4 * i) for i in range(3)]
    pointers = []
    for coord, passive, defeated in houses:
        pointer, house_type = e.alloc(0x5800), e.alloc(0x400)
        e.w32(pointer + 0x34, house_type)
        e.w8(house_type + 0x1A6, int(passive))
        e.w8(pointer + 0x13D, int(defeated))
        for i, value in enumerate(empty if coord is None else coord):
            e.w32(pointer + 0x53BC + 4 * i, value)
        e.w32(pointer + 0x5530, 0xFFFFFFFF)  # enemy-search timer expired
        e.w32(pointer + 0x5538, 0)
        e.w32(pointer + 0x54F0, 0xFFFFFFFF)  # no enemy
        pointers.append(pointer)
    items = e.alloc(4 * len(pointers))
    for i, pointer in enumerate(pointers):
        e.w32(items + 4 * i, pointer)
    e.w32(HOUSES_ITEMS, items)
    e.w32(HOUSES_COUNT, len(pointers))
    distances, angered = [], []
    e.probes[DISTANCE] = lambda em: distances.append(
        [pointers.index(em.reg('esi')), (em.reg('eax') ^ 0x80000000) - 0x80000000])

    def anger(uc):
        angered.append(pointers.index(e.arg(1)))
        e.ret(0, 2)
    e.hooks[ANGER] = anger
    e.call(SEARCH, ecx=pointers[own], ends=(SEARCH_END,), context={'case': name})
    if len(angered) > 1:
        raise OracleError(f'{name}: one anger point expected, got {angered}')
    return dict(name=name, own=own, houses=houses, distances=distances,
                enemy=angered[0] if angered else None)


def generate():
    return {'cases': [run(*case) for case in CASES]}


if __name__ == '__main__':
    finish(generate, 'enemy_search', provenance=lambda: provenance(
        scope='RA2 game.exe HouseClass AI_Building_Strategy 0x004E8990 from entry to 0x004E8AFC: '
              'the enemy search distances and the house given the anger point',
        assumptions=['x87 control word 0x0E7F (53-bit chop), which _ftol 0x0077F110 leaves set',
                     'game mode [0x00A3D298] = 1; every house enemy-search timer expired and no '
                     'enemy (+0x54F0 = -1)',
                     'centre = House+0x53BC; passive = HouseType+0x1A6; defeated = House+0x13D'],
        substitutions=['UpdateAngerNodes 0x004EEBA0: recorded and returned',
                       'operator new 0x00782017 / delete 0x00781D3B: bump allocator / no-op'],
        entry_points={'AI_Building_Strategy': SEARCH}))
