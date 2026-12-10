"""Original ground samples for Phobos JumpjetClimbPredictHeight side cells.

The original MapClass::GetCellFloorHeight 0x00578080 executes at every sampled
point on a declared flat cell block. The Phobos side-cell selection and
`Level * LevelHeight + occupy` arithmetic are supplied from
`Hooks.Jumpjet.cpp`; this corpus does not execute a Phobos DLL or a whole
locomotor. It establishes the native floor values those side cells read.
"""

from pathlib import Path
import struct

from unicorn.x86_const import UC_X86_REG_EAX

from tools.native_oracle import finish_vectors, provenance
from tools.spatial_oracle.map_queries import dwords, packed
from tools.spatial_oracle.walk_head_occupation import (
    INPUT,
    MAP,
    Original,
    TABLE,
)

GRID = 0x21000000
CELL_SIZE = 0x200
COLUMNS = range(7, 15)
ROWS = range(8, 13)
CENTER = 128
LEVEL_HEIGHT = 104
BRIDGE_HEIGHT = 416
SIDE = (11, 10)
OTHER = (10, 11)
FORWARD = (11, 11)
CURRENT = (10, 10)

CASES = [
    dict(name="diagonal_side_level", cells=[(11, 10, 3, False)], ignore=False),
    dict(name="diagonal_other_side_level", cells=[(10, 11, 3, False)], ignore=False),
    dict(name="diagonal_side_bridge", cells=[(11, 10, 0, True)], ignore=False),
    dict(name="diagonal_side_bridge_ignored", cells=[(11, 10, 0, True)], ignore=True),
    dict(name="diagonal_forward_level", cells=[(11, 11, 2, False)], ignore=False),
    dict(
        name="diagonal_forward_and_side",
        cells=[(11, 11, 2, False), (11, 10, 3, False)],
        ignore=False,
    ),
]


def cell_address(x, y):
    return GRID + ((y - ROWS.start) * len(COLUMNS) + (x - COLUMNS.start)) * CELL_SIZE


class Fixture(Original):
    def __init__(self):
        super().__init__()
        self.uc.mem_map(GRID, 0x200000)
        self.install()

    def install(self):
        table = bytearray(self.uc.mem_read(TABLE, 0x100000))
        for y in ROWS:
            for x in COLUMNS:
                cell = cell_address(x, y)
                self.uc.mem_write(cell, bytes(CELL_SIZE))
                struct.pack_into("<I", table, (y * 512 + x) * 4, cell)
                self.uc.mem_write(cell, dwords(0x7E4EEC))
                self.uc.mem_write(cell + 0x24, packed(x, y))
                self.uc.mem_write(cell + 0x44, dwords(0xFFFFFFFF))
                self.uc.mem_write(cell + 0x54, dwords(0xFFFFFFFF, 0xFFFFFFFF))
                self.uc.mem_write(cell + 0x11B, bytes((0, 0)))
        self.uc.mem_write(TABLE, bytes(table))

    def reset_cells(self):
        for y in ROWS:
            for x in COLUMNS:
                self.uc.mem_write(cell_address(x, y) + 0x11B, bytes((0, 0)))
                self.uc.mem_write(cell_address(x, y) + 0x140, dwords(0))

    def set_cell(self, x, y, level, bridge):
        self.uc.mem_write(cell_address(x, y) + 0x11B, bytes((level & 255, 0)))
        self.uc.mem_write(cell_address(x, y) + 0x140, dwords(0x100 if bridge else 0))

    def floor(self, cell):
        x, y = cell
        self.uc.mem_write(INPUT, dwords(x * 256 + CENTER, y * 256 + CENTER, 0))
        self.call(0x578080, MAP, [INPUT])
        return self.uc.reg_read(UC_X86_REG_EAX)


def native_case(fixture, case):
    fixture.reset_cells()
    for x, y, level, bridge in case["cells"]:
        fixture.set_cell(x, y, level, bridge)
    floor = {cell: fixture.floor(cell) for cell in (CURRENT, FORWARD, SIDE, OTHER)}
    for x, y, level, _ in case["cells"]:
        assert floor[(x, y)] == level * LEVEL_HEIGHT
    side_floor = floor[SIDE]
    side_height = side_floor if case["ignore"] else side_floor + (
        BRIDGE_HEIGHT
        if any((x, y) == SIDE and bridge for x, y, _, bridge in case["cells"])
        else 0
    )
    expected_max = max(floor[CURRENT], floor[FORWARD], side_height)
    return {
        "floor": {f"{x},{y}": value for (x, y), value in floor.items()},
        "selected_side": list(SIDE),
        "side_height": side_height,
        "expected_max": expected_max,
    }


def generate():
    fixture = Fixture()
    return [
        dict(
            name=case["name"],
            input=dict(
                start=[CURRENT[0] * 256 + CENTER, CURRENT[1] * 256 + CENTER, 500],
                facing=0x6000,
                speed=4.0,
                ignore_building=case["ignore"],
                cells=[
                    dict(cell=[x, y], level=level, bridge=bridge)
                    for x, y, level, bridge in case["cells"]
                ],
            ),
            native=native_case(fixture, case),
        )
        for case in CASES
    ]


def metadata():
    return provenance(
        scope=(
            "Original MapClass::GetCellFloorHeight 0x00578080 at exact points on a declared "
            "8x5 flat CellClass block. Phobos side-cell selection and Level*LevelHeight+occupy "
            "are supplied from Hooks.Jumpjet.cpp; no Phobos DLL, whole predictor or bridge "
            "object is executed."
        ),
        assumptions=[
            "Flat cells use level 0/slope 0 except the named cells; the bridge flag is CellClass+0x140 bit 0x100.",
            "LevelHeight 104 and BridgeHeight 416 are the initialized retail scalars.",
            "The first diagonal step from (10,10) at facing 0x6000 selects (11,10); owner speed is nonzero.",
        ],
        substitutions=[],
        entry_points={"ground": 0x578080},
    )


if __name__ == "__main__":
    finish_vectors(generate, Path(__file__).with_suffix(".json"), provenance=metadata)
