"""RA2 game.exe's mind control: CaptureManagerClass capture (0x00467FF0)
then release (0x004681E0) of its single slot.

Run python -m tools.ra2_ai_oracle.mind_control --check (or explicit
--write). Rust consumer: src/sim/capture_manager_tests.rs
(ra2_capture_and_release_match_game_exe).

Houses are H_ctl (the controller's), H_victim and H_prev (a previous
victim's original house). Every virtual reached on the victim, the
previous victim and the controller is a stub; SetOwningHouse (vt+0x378)
changes the stub object's house and returns 1. Team::RemoveMember
(0x006B8FB0) and 0x006D6E50 run natively. Recorded per case: the return,
the Scenario draws, whether the slot holds the victim, the victim's house
and whether its controller (+0x234) is the controller, the previous
victim's house, whether the victim is still in a team (+0x4C4), the
mission queued on it (vt+0x1D0); then the same after the release.
"""
from __future__ import annotations

from tools.native_oracle import provenance
from tools.ra2_ai_oracle.emu import Emu, finish

CAPTURE, RELEASE, RANDOM = 0x00467FF0, 0x004681E0, 0x006388A0
OWNER, CLASS_OF, TECHNO_TYPE, SET_OWNING_HOUSE, QUEUE_MISSION = 0x3C, 0x80, 0x84, 0x378, 0x1D0
# Every slot the two functions reach, with its stack argument count.
SLOTS = {OWNER: 0, CLASS_OF: 0, TECHNO_TYPE: 0, 0x32C: 0, SET_OWNING_HOUSE: 2, 0x410: 2,
         0x370: 1, QUEUE_MISSION: 2, 0x414: 2, 0x2A0: 0}
CASES = [
    dict(case='capture_plain'),
    dict(case='capture_team_member', in_team=True),
    dict(case='capture_with_previous_victim', previous=True),
    dict(case='capture_fails_immune_but_previous_released', previous=True, immune=True),
    dict(case='capture_fails_same_house', same_house=True),
    dict(case='capture_fails_already_controlled', controlled=True),
]


def run(spec):
    e = Emu()
    houses = {e.alloc(0x400): name for name in ('H_ctl', 'H_victim', 'H_prev')}
    house = {name: pointer for pointer, name in houses.items()}
    victim_type = e.alloc(0xC00)
    e.w8(victim_type + 0xAFD, int(spec.get('immune', False)))
    objects, queued, draws = {}, {}, []

    def make(label, owner):
        pointer, vtable = e.alloc(0x600), e.alloc(0x500)
        e.w32(pointer, vtable)
        e.w8(pointer + 0x14, 0x5)  # Techno | Foot
        objects[label] = dict(pointer=pointer, owner=owner)
        for slot, arguments in SLOTS.items():
            stub = e.code(b'\xc3')
            e.w32(vtable + slot, stub)
            e.hooks[stub] = (lambda s=slot, n=arguments: lambda uc: hit(label, s, n))()
        return pointer

    def hit(label, slot, arguments):
        value = 0
        if slot == OWNER:
            value = objects[label]['owner']
        elif slot in (CLASS_OF, TECHNO_TYPE):
            value = victim_type
        elif slot == SET_OWNING_HOUSE:
            objects[label]['owner'] = e.arg(0)
            value = 1
        elif slot == QUEUE_MISSION:
            queued[label] = e.arg(0)
        e.ret(value, arguments)

    e.probes[RANDOM] = lambda em: draws.append(1)
    controller = make('ctl', house['H_ctl'])
    victim = make('victim', house['H_ctl' if spec.get('same_house') else 'H_victim'])
    e.w8(victim + 0x7D, 1)  # active, so RemoveMember's Enter_Idle_Mode arm is reachable
    if spec.get('controlled'):
        e.w32(victim + 0x234, controller)
    manager = e.alloc(0x40)
    e.w32(manager + 0x2C, controller)
    if spec.get('previous'):
        previous = make('prev', house['H_ctl'])
        e.w32(previous + 0x234, controller)
        e.w32(manager + 0x24, previous)
        e.w32(manager + 0x28, house['H_prev'])
    if spec.get('in_team'):
        team = e.alloc(0x100)
        e.w32(team + 0x54, victim)
        e.w32(team + 0x48, 1)
        e.w32(victim + 0x4C4, team)
        e.w32(victim + 0x34, 0xDEAD)  # not the team's leader (+0x70)
    e.call(CAPTURE, ecx=manager, args=(victim,), context={'case': spec['case'], 'call': 'capture'})
    returned = e.reg('eax') & 0xFF

    def state():
        return dict(draws=len(draws), victim_owner=houses[objects['victim']['owner']],
                    controlled=e.r32(victim + 0x234) == controller)
    out = dict(case=spec['case'], previous=spec.get('previous', False), ret=returned, **state(),
               held=e.r32(manager + 0x24) == victim,
               previous_owner=houses[objects['prev']['owner']] if 'prev' in objects else None,
               in_team_after=e.r32(victim + 0x4C4) != 0, queued_mission=queued.get('victim'))
    draws.clear()
    e.call(RELEASE, ecx=manager, context={'case': spec['case'], 'call': 'release'})
    out['release'] = state()
    return out


def generate():
    return [run(spec) for spec in CASES]


if __name__ == '__main__':
    finish(generate, 'mind_control', provenance=lambda: provenance(
        scope='RA2 game.exe CaptureManagerClass capture 0x00467FF0 then release 0x004681E0 of the single '
              'slot: a plain victim, one in a team, a slot already holding a previous victim, an '
              'ImmuneToPsionics target with a previous victim, a target of the controller\'s house, a '
              'target already controlled',
        assumptions=['Team::RemoveMember 0x006B8FB0 and 0x006D6E50 run natively',
                     'the victim is an active Foot Techno; ImmuneToPsionics= at TechnoType+0xAFD'],
        substitutions=['every virtual reached on the victim, the previous victim and the controller is a '
                       'stub; SetOwningHouse (vt+0x378) records the house and returns 1; Owner (vt+0x3C) '
                       'answers the recorded house',
                       'RandomClass::Random 0x006388A0 is counted'],
        entry_points={'CaptureManagerClass capture': CAPTURE,
                      'CaptureManagerClass release': RELEASE}))
