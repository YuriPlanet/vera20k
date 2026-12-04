"""RA2 game.exe's team script action 55, Iron Curtain the team (0x006BE010).

Run python -m tools.ra2_ai_oracle.super_action --check (or explicit
--write). Rust consumer: src/sim/team_script_vm/super_actions_tests.rs
(ra2_iron_curtain_action_matches_native).

One live joined Unit member, the team's centre object at cell centre
(30, 40), and one Super per row: its Type=, RechargeTime=, charged
(Super+0x57), granted (+0x55), charge timer start (+0x2C) and duration
(+0x34), with AIMinorSuperReadyPercent= (Rules+0xB80) as the row's float
bits and Frame (0x00A40D2C) the row's. Recorded: each Fire_SW call
(first argument, cell), whether the step completed (team+0x80) and every
house offset the action reads (house_reads) over a whole HouseClass-sized
block: only its Supers vector, so no power field is ever asked.
"""
from __future__ import annotations

import struct

from unicorn import UC_HOOK_MEM_READ

from tools.native_oracle import provenance
from tools.ra2_ai_oracle.emu import RULES_PTR, Emu, finish

ACTION, FIRE_SW, FRAME = 0x006BE010, 0x004E68D0, 0x00A40D2C
PERCENT = struct.unpack('<I', struct.pack('<f', 0.7))[0]
CENTRE = [30 * 256 + 128, 40 * 256 + 128, 0]
F = 10000
HOUSE_SIZE = 0x6000


def case(name, recharge, kind=1, charged=False, granted=True, start=-1, left=0, percent=PERCENT):
    return dict(name=name, frame=F, percent=percent, centre=CENTRE,
                supers=[dict(kind=kind, recharge=recharge, charged=charged, granted=granted,
                             start=start, left=left)])


CASES = [
    case('charged_fires_no_power_check', 4500, charged=True),
    case('ratio_below_threshold_waits', 4500, start=F - 3500, left=4500),
    case('ratio_above_threshold_finishes', 4500, start=F - 2500, left=4500),
    case('not_present_finishes', 4500, granted=False, start=F - 3500, left=4500),
    case('timer_unstarted_full_duration', 4500, left=1000),
    case('expired_timer_zero_remaining_waits', 4500, start=F - 9000, left=4500),
    case('recharge0_remaining0_nan_finishes', 0, start=F),
    case('recharge0_remaining5_inf_finishes', 0, start=F, left=5),
    case('negative_recharge_waits', -100, start=F, left=5),
    case('exact_threshold_3_of_10', 10, start=F, left=3),
    case('no_iron_curtain_type_finishes', 4500, kind=0, charged=True),
]


def run(row):
    e = Emu()
    e.w32(FRAME, row['frame'])
    rules = e.alloc(0x2000)
    e.w32(RULES_PTR, rules)
    e.w32(rules + 0xB80, row['percent'])
    (sw,) = row['supers']
    kind = e.alloc(0x200)
    e.w32(kind + 0xB4, sw['kind'])
    e.w32(kind + 0xB0, sw['recharge'])
    super_weapon = e.alloc(0x80)
    e.w32(super_weapon + 0x24, kind)
    e.w8(super_weapon + 0x57, int(sw['charged']))
    e.w8(super_weapon + 0x55, int(sw['granted']))
    e.w32(super_weapon + 0x2C, sw['start'])
    e.w32(super_weapon + 0x34, sw['left'])
    # A whole HouseClass, so any house field the action reads lands inside.
    house, supers = e.alloc(HOUSE_SIZE), e.alloc(16)
    house_reads = set()

    def read(uc, access, address, size, value, data):
        if house <= address < house + HOUSE_SIZE:
            house_reads.add(address - house)
    e.uc.hook_add(UC_HOOK_MEM_READ, read)
    e.w32(supers, super_weapon)
    e.w32(house + 0x1A0, supers)
    e.w32(house + 0x1AC, 1)
    member_type = e.alloc(0x600)
    e.w32(member_type + 0x544, 1)
    stubs = {name: e.code(b'\xc3') for name in ('type', 'what', 'coord')}
    vtable = e.alloc(0x600)
    for offset, name in ((0x80, 'type'), (0x2C, 'what'), (0x48, 'coord')):
        e.w32(vtable + offset, stubs[name])
    member = e.alloc(0x600)
    e.w32(member, vtable)
    e.w8(member + 0x7D, 1)
    e.w32(member + 0x6C, 100)
    e.w8(member + 0x579, 1)
    e.w32(member + 0x1B4, house)
    centre = e.alloc(0x40)
    e.w32(centre, vtable)
    team = e.alloc(0x100)
    e.w32(team + 0x54, member)
    e.w32(team + 0x34, centre)
    e.hooks[stubs['type']] = lambda uc: e.ret(member_type, 0)
    e.hooks[stubs['what']] = lambda uc: e.ret(1, 0)  # Unit

    def coord(uc):
        out = e.arg(0)
        e.w(out, struct.pack('<iii', *row['centre']))
        e.ret(out, 1)
    e.hooks[stubs['coord']] = coord
    fired = []

    def fire(uc):
        x, y = struct.unpack('<hh', e.rb(e.arg(1), 4))
        fired.append([e.arg(0), [x, y]])
        e.ret(1, 2)
    e.hooks[FIRE_SW] = fire
    e.call(ACTION, ecx=team, args=(0, 0), context={'case': row['name']})
    return dict(row, fired=fired, complete=bool(e.r8(team + 0x80)),
                house_reads=sorted(house_reads))


def generate():
    return [run(row) for row in CASES]


if __name__ == '__main__':
    finish(generate, 'super_action', provenance=lambda: provenance(
        scope='RA2 game.exe team script action 55 (Iron Curtain the team) 0x006BE010: one live joined '
              'Unit member and one Super with the row\'s Type=, RechargeTime=, charge state and timer',
        assumptions=['the house\'s Supers vector (+0x1A0, count +0x1AC) holds the row\'s one Super; '
                     'Frame (0x00A40D2C) is the row\'s frame',
                     'the house is a zeroed 0x6000-byte block, a whole HouseClass; house_reads '
                     'records each offset the action reads from it'],
        substitutions=['HouseClass::Fire_SW 0x004E68D0 records its arguments and returns 1',
                       'the member\'s Type (vt+0x80), What_Am_I (vt+0x2C, Unit) and the centre\'s '
                       'coordinate (vt+0x48) answer fixed values'],
        entry_points={'TeamClass script action 55': ACTION}))
