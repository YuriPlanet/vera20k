"""RA2 game.exe's base defense values (BuildingTypeClass 0x0045EAA0).

Run python -m tools.ra2_ai_oracle.base_defense_values --check (or explicit
--write). Rust consumer: src/rules/ruleset/loading.rs
(ra2_base_defense_values_match_native_execution,
ra2_base_defense_values_keep_what_earlier_passes_wrote).

- synthetic: one BuildingType per row with the row's weapon (Damage, ROF,
  projectile AA/AG, Verses text) and IsBaseDefense=, at the row's
  [AI] MaximumBaseDefenseValue=, starting from zero values.
- passes: retail rules.ini (tools/ra2_ai_oracle/retail.py), each listed type
  run once on the retail data and again, over those values, on the data
  with `layer` merged in, as game.exe runs it after each Rules pass.
"""
from __future__ import annotations

from pathlib import Path

from tools.native_oracle import provenance
from tools.ra2_ai_oracle.emu import RULES_PTR, Emu, finish
from tools.ra2_ai_oracle import retail

CALC = 0x0045EAA0
IS_BASE_DEFENSE, PRIMARY, VALUES = 0x138A, 0x74C, (0x11D8, 0x11DC, 0x11E0)
PROJECTILE, DAMAGE, WARHEAD, ROF = 0xA0, 0xA4, 0xAC, 0xB0
AA, AG, VERSES = 0x274, 0x275, 0xA0
MAXIMUM_VALUE = 0x9CC

SYNTHETIC = [
    # id, Damage, ROF, AA, AG, first five Verses, IsBaseDefense
    ('ODD', 7, 33, True, True, '0.35,0.1,0.2,0.33,0.67', True),
    ('FAST', 100, 1, True, True, '1,1,1,1,1', True),
    ('NOAAAG', 13, 7, False, False, '1,1,1,1,1', True),
    ('CHOP', 50, 40, True, False, '60%,60%,60%,60%,60%', True),
    ('NEG', -30, 20, True, True, '1,1,1,1,1', True),
    ('TINY', 3, 60, True, True, '0.9,0.9,0.9,0.9,0.9', True),
    ('NOTBD', 50, 26, False, True, '100%,80%,70%,50%,25%', False),
]
CAPS = {60: None, 25: None, 1000: ('FAST', 'CHOP')}
VERSES_TAIL = ',1,1,1,1,1,1'
LAYER = '[NASAM]\nIsBaseDefense=no\n[GAPILL]\nPrimary=RedEye2\n[InvisibleHigh]\nAG=no\n'
PASS_TYPES = ('NASAM', 'GAPILL', 'ATESLA')


def run(cap, base_defense, weapon, before=(0, 0, 0)):
    e = Emu()
    rules = e.alloc(0x2000)
    e.w32(RULES_PTR, rules)
    e.w32(rules + MAXIMUM_VALUE, cap)
    kind = e.alloc(0x1400)
    e.w8(kind + IS_BASE_DEFENSE, int(base_defense))
    for offset, value in zip(VALUES, before):
        e.w32(kind + offset, value)
    if weapon is not None:
        weapon_type, bullet, warhead = e.alloc(0x200), e.alloc(0x300), e.alloc(0x200)
        e.w32(kind + PRIMARY, weapon_type)
        e.w32(weapon_type + PROJECTILE, bullet)
        e.w32(weapon_type + DAMAGE, weapon['damage'])
        e.w32(weapon_type + WARHEAD, warhead)
        e.w32(weapon_type + ROF, weapon['rof'])
        e.w8(bullet + AA, int(weapon['aa']))
        e.w8(bullet + AG, int(weapon['ag']))
        for slot, value in enumerate(weapon['verses']):
            e.wf64(warhead + VERSES + 8 * slot, value)
    e.call(CALC, ecx=kind, context={'cap': cap, 'weapon': weapon, 'before': list(before)})
    return [e.ri32(kind + offset) for offset in VALUES]


def synthetic():
    rows = []
    for cap, only in CAPS.items():
        for name, damage, rof, aa, ag, verses, base_defense in SYNTHETIC:
            if only and name not in only:
                continue
            weapon = dict(damage=damage, rof=rof, aa=aa, ag=ag,
                          verses=retail.verses(verses + VERSES_TAIL))
            rows.append(dict(id=name, cap=cap, damage=damage, rof=rof, aa=aa, ag=ag,
                             verses=verses + VERSES_TAIL, base_defense=base_defense,
                             values=run(cap, base_defense, weapon)))
    return rows


def passes():
    ini = retail.Ini()
    layered = retail.Ini()
    current = None
    for line in LAYER.splitlines():
        if line.startswith('['):
            current = line.strip('[]')
            layered.sections.setdefault(current, {})
        else:
            key, value = line.split('=', 1)
            layered.sections[current][key] = value
    cap = retail.read_int(ini.get('AI', 'MaximumBaseDefenseValue'), 60)

    def values(data, name, before=(0, 0, 0)):
        section = data.sections[name]
        return run(cap, retail.read_bool(section.get('IsBaseDefense'), False),
                   retail.weapon(data, section['Primary']), before)
    return [[name, values(layered, name, values(ini, name))] for name in PASS_TYPES]


def generate():
    return {'synthetic': synthetic(), 'layer': LAYER, 'passes': passes()}


if __name__ == '__main__':
    finish(generate, 'base_defense_values', source_paths={'retail': Path(retail.__file__)},
           provenance=lambda: provenance(
               scope='RA2 game.exe BuildingTypeClass base defense values 0x0045EAA0: synthetic weapons '
                     'at three caps, and retail types over the values an earlier Rules pass wrote',
               assumptions=['x87 control word 0x0E7F (53-bit chop), which _ftol 0x0077F110 leaves set',
                            'fields: IsBaseDefense +0x138A, Primary +0x74C, values +0x11D8/+0x11DC/+0x11E0; '
                            'Weapon Projectile +0xA0, Damage +0xA4, Warhead +0xAC, ROF +0xB0; '
                            'Bullet AA +0x274, AG +0x275; Warhead Verses +0xA0; Rules +0x9CC',
                            'passes: retail RA2 rules.ini; the second pass merges the layer over it'],
               substitutions=['Verses doubles as Warhead Read_INI 0x007204E0 stores them: '
                              'atoi(token) * 0.01 under round-toward-zero for a % token, else atof',
                              'the Rules object holds only MaximumBaseDefenseValue='],
               entry_points={'BuildingTypeClass base defense values': CALC}))
