"""RA2 game.exe's computer base defense choice (HouseClass 0x004F1190).

Run python -m tools.ra2_ai_oracle.base_defense_choice --check (or explicit
--write). Rust consumer: src/sim/ai_base_defense_tests.rs
(ra2_choices_match_native_execution).

Each case builds every retail BuildingType (tools/ra2_ai_oracle/retail.py)
as a native object, their values from the original 0x0045EAA0 unless the
case writes `values`, and a house with the case's buildings (and their
upgrade slots, Building+0x4C0) around its plan centre. AI_ChooseNextProduction
runs from entry (node 0, no threat-cell vector) through coverage, gaps,
the three candidate lists, the Scenario RNG's weighted draw, to the pick
(0x004F1AAE) or the no-candidate exit (0x004F17BF); the site search is not
run. Recorded: per-quadrant [air, armor, infantry] sums at 0x004F14C2, the
gap float bits at 0x004F16C8, the candidate lists, each Random(min, max)
with its answer, the pick and its quadrant, and the RNG cursors after.
"""
from __future__ import annotations

from pathlib import Path

from tools.native_oracle import provenance
from tools.ra2_ai_oracle import retail
from tools.ra2_ai_oracle.base_defense_values import run as base_defense_values
from tools.ra2_ai_oracle.emu import RULES_PTR, SCEN_PTR, Emu, finish

CHOOSE, PICKED, NO_CANDIDATE = 0x004F1190, 0x004F1AAE, 0x004F17BF
RANDOM, RANDOM_RETURN, SEED = 0x006388A0, 0x004F1A2D, 0x00638790
SUMS, GAPS = 0x004F14C2, 0x004F16C8
BUILDING_TYPES, HOUSE_TYPES = 0x00A35CD8, 0x00A35D08
BUILDING_TYPE_VTABLE, BUILDING_VTABLE, TYPE_LIST_VTABLE = 0x0079D1F8, 0x0079CBBC, 0x007A5E4C
VALUES = (0x11D8, 0x11DC, 0x11E0)
COUNTRIES = ['Americans', 'Alliance', 'French', 'Germans', 'British', 'Africans', 'Arabs',
             'Confederation', 'Russians', 'GDI', 'Nod', 'Neutral', 'Special']
PREREQUISITE_GROUPS = {-1: ('BuildPower', 0x7E4), -2: ('BuildWeapons', 0x854),
                       -3: ('BuildBarracks', 0x81C), -4: ('BuildRadar', 0x8E0),
                       -5: ('BuildTech', 0x838), -6: ('BuildRefinery', 0x800)}
GROUP_NAMES = {'POWER': -1, 'FACTORY': -2, 'BARRACKS': -3, 'RADAR': -4, 'TECH': -5, 'PROC': -6}

SOVIET = [['NACNST', 50, 50], ['NAPOWR', 46, 50], ['NAHAND', 54, 50], ['NARADR', 50, 46],
          ['NAREFN', 50, 55]]
ALLIED = [['GACNST', 50, 50], ['GAPOWR', 46, 50], ['GAPILE', 54, 50], ['GAAIRC', 50, 46],
          ['GAREFN', 50, 55]]


def case(name, country, buildings, seed=0, **extra):
    return dict(name=name, seed=seed, prerolls=extra.pop('prerolls', 0), country=country,
                tech=extra.pop('tech', 10), center=[50, 50], buildings=buildings, **extra)


CASES = [
    case('soviet_bare', 'Russians', SOVIET),
    case('soviet_bare', 'Russians', SOVIET, seed=1),
    case('allied_bare', 'Americans', ALLIED),
    case('allied_bare', 'Americans', ALLIED, seed=1),
    case('soviet_no_radar', 'Russians', [b for b in SOVIET if b[0] != 'NARADR']),
    case('soviet_one_tesla_east', 'Russians', SOVIET + [['TESLA', 60, 50]]),
    case('soviet_flak_teslas', 'Russians', SOVIET + [['TESLA', 60, 50], ['TESLA', 40, 50],
                                                     ['TESLA', 50, 40], ['TESLA', 50, 60],
                                                     ['NALASR', 58, 52]]),
    case('allied_prism_ring', 'Americans', ALLIED + [['ATESLA', 60, 50], ['ATESLA', 40, 50],
                                                     ['ATESLA', 50, 40], ['ATESLA', 50, 60],
                                                     ['GAPILL', 61, 49], ['GAPILL', 39, 51]]),
    case('allied_aa_heavy_south', 'Americans', ALLIED + [['NASAM', 50, 60], ['NASAM', 52, 60],
                                                         ['GAPILL', 50, 40]]),
    case('soviet_techlevel1', 'Russians', SOVIET, tech=1),
    case('captured_both_cy', 'Russians', SOVIET + [['GACNST', 44, 44], ['GAPILE', 44, 56]]),
    case('soviet_prerolled', 'Russians', SOVIET, prerolls=37),
    case('quadrant_probe_N', 'Russians', SOVIET + [['NALASR', 50, 40]]),
    case('quadrant_probe_S', 'Russians', SOVIET + [['NALASR', 50, 60]]),
    case('mixed_armor_weak', 'Russians',
         SOVIET + [['NALASR', x, y] for x, y in ((50, 40), (60, 50), (50, 60), (40, 50))]
         + [['NAFLAK', x, y] for x, y in ((51, 40), (61, 50), (51, 60), (41, 50))]),
    # No prerequisite stands: no list has a candidate.
    case('no_factory_no_cy', 'Russians', [['NAPOWR', 46, 50]], seed=7),
    case('single_air', 'Russians', SOVIET, seed=3,
         values={'NALASR': [0, 0, 0], 'TESLA': [0, 0, 0], 'NAFLAK': [60, 0, 0]}),
    # 0x00451710/0x00451760/0x004517B0: a type value of 0 or less reads the
    # first upgrade's positive value, else 0.
    case('upgrade_supplies_value_north', 'Russians', SOVIET + [['NAPOWR', 50, 40]],
         upgrades={'5': [None, 'NAFLAK', None]}),
    case('upgrade_fills_zero_value_north', 'Russians',
         SOVIET + [['TESLA', 50, 40], ['TESLA', 60, 50], ['TESLA', 50, 60], ['TESLA', 40, 50]],
         upgrades={'5': ['NAFLAK', None, None]}),
    case('negative_value_reads_zero_north', 'Russians', SOVIET + [['TESLA', 50, 40]],
         values={'TESLA': [-200, 30, 0]}),
]


class World:
    """Every retail BuildingType as a native object (vtable 0x0079D1F8)."""

    def __init__(self, e, ini, values):
        self.e = e
        self.names = ini.type_list('BuildingTypes')
        self.index = {name: i for i, name in enumerate(self.names)}
        cap = retail.read_int(ini.get('AI', 'MaximumBaseDefenseValue'), 60)
        rules = e.alloc(0x1500)
        e.w32(RULES_PTR, rules)
        e.w32(rules + 0x9CC, cap)
        # PadAircraft= holds one aircraft with an empty Dock list.
        aircraft, docks, pads = e.alloc(0x400), e.alloc(16), e.alloc(16)
        e.w32(aircraft + 0x3B0, docks)
        e.w32(pads, aircraft)
        e.w32(rules + 0xA0C, pads)
        e.w8(rules + 0x142C, 1)
        self.types = []
        for i, name in enumerate(self.names):
            kind = e.alloc(0x1400)
            self.types.append(kind)
            section = ini.sections.get(name, {})
            e.w32(kind, BUILDING_TYPE_VTABLE)
            e.w32(kind + 0x550, retail.read_int(section.get('Cost'), 0))
            e.w32(kind + 0xBA0, 5 if section.get('BuildCat', '').lower() == 'combat' else 0)
            e.w32(kind + 0x55C, retail.read_int(section.get('TechLevel'), -1))
            owners = 0
            for owner in (section.get('Owner') or '').split(','):
                if owner.strip() in COUNTRIES:
                    owners |= 1 << COUNTRIES.index(owner.strip())
            e.w32(kind + 0x5E8, owners)
            e.w8(kind + 0x138A, int(retail.read_bool(section.get('IsBaseDefense'), False)))
            e.w32(kind + 0xB90, i)
        for i, name in enumerate(self.names):
            prerequisites = []
            for prerequisite in (ini.get(name, 'Prerequisite') or '').split(','):
                prerequisite = prerequisite.strip()
                if prerequisite.upper() in GROUP_NAMES:
                    prerequisites.append(GROUP_NAMES[prerequisite.upper()] & 0xFFFFFFFF)
                elif prerequisite in self.index:
                    prerequisites.append(self.index[prerequisite])
            e.vector(self.types[i] + 0x560, prerequisites)
        for key, offset in PREREQUISITE_GROUPS.values():
            items = [self.types[self.index[x.strip()]] for x in (ini.get('AI', key) or '').split(',')
                     if x.strip() in self.index]
            e.vector(rules + offset, items, vtable=TYPE_LIST_VTABLE)
        for i, name in enumerate(self.names):
            section = ini.sections.get(name, {})
            if not retail.read_bool(section.get('IsBaseDefense'), False):
                continue
            weapon = retail.weapon(ini, section['Primary']) if section.get('Primary') else None
            written = values.get(name) or base_defense_values(cap, True, weapon)
            for offset, value in zip(VALUES, written):
                e.w32(self.types[i] + offset, value)
        e.vector(BUILDING_TYPES, self.types)
        house_types = []
        for i, country in enumerate(COUNTRIES):
            house_type = e.alloc(0x200)
            e.w(house_type + 0x24, country.encode() + b'\0')
            e.w(house_type + 100, country.encode() + b'\0')
            e.w32(house_type + 0xB8, i)
            house_types.append(house_type)
        e.vector(HOUSE_TYPES, house_types)
        scenario = e.alloc(0x800)
        e.w32(SCEN_PTR, scenario)
        self.rng = scenario + 0x218

    def name(self, pointer):
        return self.names[self.types.index(pointer)]


def run_case(ini, row):
    e = Emu()
    world = World(e, ini, row.get('values', {}))
    e.call(SEED, ecx=world.rng, args=(row['seed'],))
    for _ in range(row['prerolls']):
        e.call(RANDOM, ecx=world.rng, args=(0, 99))
    house, house_type = e.alloc(0x16000), e.alloc(0x400)
    e.w32(house + 0x34, house_type)
    e.w(house_type + 0x98, row['country'].encode() + b'\0')
    e.wf32(house_type + 0x120, 1.0)
    e.wf32(house_type + 0x124, 1.0)
    e.w32(house + 0x11C, row['tech'])
    cx, cy = row['center']
    e.w16(house + 0x5640, cx)
    e.w16(house + 0x5642, cy)
    for offset, value in zip((0x5644, 0x5648, 0x564C, 0x5650), (cx - 15, cy - 15, 30, 30)):
        e.w32(house + offset, value)
    buildings = []
    for i, (name, x, y) in enumerate(row['buildings']):
        building = e.alloc(0x800)
        e.w32(building, BUILDING_VTABLE)
        e.w32(building + 0x418, world.types[world.index[name]])
        for slot, upgrade in enumerate(row.get('upgrades', {}).get(str(i), [None] * 3)):
            e.w32(building + 0x4C0 + 4 * slot, world.types[world.index[upgrade]] if upgrade else 0)
        e.w32(building + 0x88, x * 256 + 128)
        e.w32(building + 0x8C, y * 256 + 128)
        buildings.append(building)
    items = e.alloc(4 * len(buildings))
    for i, building in enumerate(buildings):
        e.w32(items + 4 * i, building)
    e.w32(house + 0x6C, items)
    e.w32(house + 0x78, len(buildings))
    nodes = e.alloc(16 * 4)
    for i in range(4):
        e.w32(nodes + 16 * i, 0xFFFFFFFF)
    e.w32(house + 0x55F8, nodes)
    e.w32(house + 0x5604, 4)
    asked, answers, seen = [], [], {}

    def on_random(em):
        sp = em.reg('esp')
        asked.append([em.ri32(sp + 4), em.ri32(sp + 8)])
    e.probes[RANDOM] = on_random
    e.probes[RANDOM_RETURN] = lambda em: answers.append(em.reg('eax'))

    def on_sums(em):
        sp = em.reg('esp')
        seen['sums'] = [[em.ri32(sp + 0x88 + 4 * q), em.ri32(sp + 0x48 + 4 * q),
                         em.ri32(sp + 0x2C + 4 * q)] for q in range(4)]

    def on_gaps(em):
        sp = em.reg('esp')
        seen['gaps'] = [f'0x{em.r32(sp + offset):08x}' for offset in (0x20, 0x14, 0x18)]
    e.probes[SUMS] = on_sums
    e.probes[GAPS] = on_gaps
    end = e.call(CHOOSE, ecx=house, args=(0, 0), ends=(PICKED, NO_CANDIDATE),
                 context={'case': row['name'], 'seed': row['seed']})
    out = dict(row, draws=[[low, high, answer] for (low, high), answer in zip(asked, answers)],
               sums=seen['sums'], gaps=seen['gaps'])
    if end == PICKED:
        sp = e.reg('esp')
        out['chosen'] = world.name(e.reg('edi'))
        out['quadrant'] = e.ri32(sp + 0x60)
        lists = []
        for offset in (0xC4, 0xDC, 0xAC):  # air, armor, infantry lists
            items, count = e.r32(sp + offset + 4), e.ri32(sp + offset + 0x10)
            lists.append([world.name(e.r32(items + 4 * k)) for k in range(count)])
        out['candidates'] = lists
    else:
        out['chosen'] = None
    out['rng_after'] = [e.ri32(world.rng + 4), e.ri32(world.rng + 8)]
    return out


def generate():
    ini = retail.Ini()
    return {'cases': [run_case(ini, row) for row in CASES]}


if __name__ == '__main__':
    here = Path(__file__).resolve().parent
    finish(generate, 'base_defense_choice',
           source_paths={'retail': here / 'retail.py', 'values': here / 'base_defense_values.py'},
           provenance=lambda: provenance(
               scope='RA2 game.exe HouseClass AI_ChooseNextProduction 0x004F1190 from entry (node 0, '
                     'no threat-cell vector) to the pick or the no-candidate exit, on retail RA2 '
                     'rules.ini BuildingTypes',
               assumptions=['fresh emulator per case; x87 control word 0x0E7F (53-bit chop)',
                            'values from the original 0x0045EAA0 on each IsBaseDefense= type, '
                            "or the case's values written over them",
                            'BuildingClass objects use the original vtable 0x0079CBBC; cell = '
                            'coordinate / 256; upgrade slots at Building+0x4C0',
                            'the Scenario RandomClass ([0x00A3D290]+0x218) seeded by 0x00638790(seed), '
                            "then drawn Random(0, 99) 'prerolls' times"],
               substitutions=['operator new 0x00782017 / delete 0x00781D3B: bump allocator / no-op',
                              'BuildingType Cost=, BuildCat=, TechLevel=, Owner=, Prerequisite= and the '
                              '[AI] Build* lists written as their readers store them'],
               entry_points={'AI_ChooseNextProduction': CHOOSE}))
