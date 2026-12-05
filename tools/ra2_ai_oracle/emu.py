"""Run original RA2 game.exe code under Unicorn for RA2 Mode's AI references.

The shared runner (tools/native_oracle.py) loads gamemd.exe; these producers
run the original Red Alert 2 executable instead. Set VERA20K_RA2_GAME_EXE to
that game.exe. As with gamemd.exe, every copy is treated as the same game: no
identity check, and no hash of it is ever recorded (finish() refuses one).

The image maps through native_oracle.map_pe32_image at its preferred base,
with zero-filled gaps and BSS and no Windows loader. operator new
(0x00782017) and delete (0x00781D3B) are a bump allocator and a no-op;
every other substitution is declared by the producer. Execution runs through
native_oracle.run_checked, so each run must reach a declared endpoint.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import struct

from unicorn import Uc, UC_ARCH_X86, UC_MODE_32, UC_HOOK_CODE
from unicorn.x86_const import (UC_X86_REG_EAX, UC_X86_REG_EBP, UC_X86_REG_EBX,
                               UC_X86_REG_ECX, UC_X86_REG_EDI, UC_X86_REG_EDX,
                               UC_X86_REG_EIP, UC_X86_REG_ESI, UC_X86_REG_ESP,
                               UC_X86_REG_FPCW)

from tools.native_oracle import OracleError, finish_vectors, map_pe32_image, run_checked

HERE = Path(__file__).resolve().parent
IMAGE_BASE = 0x00400000
STACK, STACK_SIZE = 0x10000000, 0x200000
HEAP, HEAP_SIZE = 0x20000000, 0x4000000
RET_MAGIC = 0x30000000
OP_NEW, OP_DELETE = 0x00782017, 0x00781D3B
RULES_PTR = 0x00839848   # RulesClass *
SCEN_PTR = 0x00A3D290    # ScenarioClass * (its RandomClass at +0x218)
# _ftol 0x0077F110 loads 0x0E7F (53-bit chop) and never restores it.
FPCW_GAME = 0x0E7F
REGISTERS = {'eax': UC_X86_REG_EAX, 'ebx': UC_X86_REG_EBX, 'ecx': UC_X86_REG_ECX,
             'edx': UC_X86_REG_EDX, 'esi': UC_X86_REG_ESI, 'edi': UC_X86_REG_EDI,
             'ebp': UC_X86_REG_EBP, 'esp': UC_X86_REG_ESP}


def configured_game_exe() -> Path:
    explicit = os.environ.get('VERA20K_RA2_GAME_EXE')
    if not explicit:
        raise OracleError('Set VERA20K_RA2_GAME_EXE to the original Red Alert 2 game.exe')
    path = Path(explicit).expanduser().resolve()
    if not path.is_file():
        raise OracleError(f'Missing original executable: {path}')
    return path


_IMAGE: bytes | None = None


def image_bytes() -> bytes:
    global _IMAGE
    if _IMAGE is None:
        _IMAGE = configured_game_exe().read_bytes()
    return _IMAGE


def image_size(data: bytes) -> int:
    pe = struct.unpack_from('<I', data, 0x3C)[0]
    return (struct.unpack_from('<I', data, pe + 24 + 56)[0] + 0xFFF) & ~0xFFF


class Emu:
    """One fresh game.exe machine: image, stack, heap and a return address."""

    def __init__(self, fpcw: int = FPCW_GAME):
        data = image_bytes()
        self.uc = uc = Uc(UC_ARCH_X86, UC_MODE_32)
        map_pe32_image(uc, data, image_base=IMAGE_BASE, image_size=image_size(data),
                       header_size=min(0x1000, len(data)))
        uc.mem_map(STACK, STACK_SIZE)
        uc.mem_map(HEAP, HEAP_SIZE)
        uc.mem_map(RET_MAGIC, 0x1000)
        self.brk = HEAP + 0x1000
        self.fpcw = fpcw
        self.hooks = {OP_NEW: self._op_new, OP_DELETE: self._op_delete}
        self.probes = {}
        uc.hook_add(UC_HOOK_CODE, self._code)

    # memory
    def alloc(self, n: int, align: int = 16) -> int:
        self.brk = (self.brk + align - 1) & ~(align - 1)
        p = self.brk
        self.brk += max(n, 4)
        if self.brk >= HEAP + HEAP_SIZE:
            raise OracleError('fixture heap exhausted')
        self.uc.mem_write(p, b'\0' * max(n, 4))
        return p

    def code(self, blob: bytes) -> int:
        p = self.alloc(len(blob))
        self.uc.mem_write(p, blob)
        return p

    def w(self, a, b): self.uc.mem_write(a, bytes(b))
    def w32(self, a, v): self.w(a, struct.pack('<I', v & 0xFFFFFFFF))
    def w16(self, a, v): self.w(a, struct.pack('<H', v & 0xFFFF))
    def w8(self, a, v): self.w(a, bytes([v & 0xFF]))
    def wf64(self, a, v): self.w(a, struct.pack('<d', v))
    def wf32(self, a, v): self.w(a, struct.pack('<f', v))
    def r32(self, a): return struct.unpack('<I', self.uc.mem_read(a, 4))[0]
    def ri32(self, a): return struct.unpack('<i', self.uc.mem_read(a, 4))[0]
    def r8(self, a): return self.uc.mem_read(a, 1)[0]
    def rb(self, a, n): return bytes(self.uc.mem_read(a, n))
    def reg(self, name): return self.uc.reg_read(REGISTERS[name])
    def set_reg(self, name, value): self.uc.reg_write(REGISTERS[name], value & 0xFFFFFFFF)

    def vector(self, addr: int, items, vtable: int = 0) -> int:
        """A DynamicVectorClass at addr: +0 vtable, +4 items, +8 capacity,
        +0xC allocated flag, +0x10 count, +0x14 growth."""
        buf = self.alloc(4 * max(1, len(items)))
        for i, item in enumerate(items):
            self.w32(buf + 4 * i, item)
        if vtable:
            self.w32(addr, vtable)
        self.w32(addr + 4, buf)
        self.w32(addr + 8, len(items))
        self.w8(addr + 0xC, 0)
        self.w32(addr + 0x10, len(items))
        self.w32(addr + 0x14, 10)
        return buf

    # substitutions
    def ret(self, eax: int, nargs: int) -> None:
        """Return from a stdcall/thiscall callee with eax, popping nargs words."""
        uc = self.uc
        sp = uc.reg_read(UC_X86_REG_ESP)
        ra = self.r32(sp)
        uc.reg_write(UC_X86_REG_EAX, eax & 0xFFFFFFFF)
        uc.reg_write(UC_X86_REG_ESP, sp + 4 + 4 * nargs)
        uc.reg_write(UC_X86_REG_EIP, ra)

    def arg(self, index: int) -> int:
        """The index-th stack argument at a callee's entry."""
        return self.r32(self.uc.reg_read(UC_X86_REG_ESP) + 4 + 4 * index)

    def _op_new(self, uc):
        self.ret(self.alloc(self.arg(0)), 0)

    def _op_delete(self, uc):
        self.ret(0, 0)

    def _code(self, uc, addr, size, _):
        hook = self.hooks.get(addr)
        if hook is not None:
            hook(uc)
            return
        probe = self.probes.get(addr)
        if probe is not None:
            probe(self)

    # execution
    def call(self, fn: int, *, ecx: int = 0, edx: int = 0, args=(), ends=(),
             required=(), context=None, count: int = 5_000_000) -> int:
        """Run fn (thiscall or stdcall) to its return, or to one of ends."""
        sp = STACK + STACK_SIZE - 0x1000 - 4 * len(args)
        for i, a in enumerate(args):
            self.w32(sp + 4 * i, a)
        sp -= 4
        self.w32(sp, RET_MAGIC)
        uc = self.uc
        uc.reg_write(UC_X86_REG_ESP, sp)
        uc.reg_write(UC_X86_REG_EBP, 0)
        uc.reg_write(UC_X86_REG_ECX, ecx & 0xFFFFFFFF)
        uc.reg_write(UC_X86_REG_EDX, edx & 0xFFFFFFFF)
        uc.reg_write(UC_X86_REG_FPCW, self.fpcw)
        return run_checked(uc, fn, (RET_MAGIC, *ends), count=count,
                           required_addresses=required, context=context)

    def run(self, begin: int, ends, *, required=(), context=None, count: int = 5_000_000) -> int:
        """Run an interior block whose registers and stack the caller set up."""
        self.uc.reg_write(UC_X86_REG_FPCW, self.fpcw)
        return run_checked(self.uc, begin, tuple(ends), count=count,
                           required_addresses=required, context=context)

    def stack_frame(self, words: int = 0x100) -> int:
        """A zeroed stack frame for an interior block; returns its ESP."""
        sp = STACK + STACK_SIZE - 0x2000 - 4 * words
        self.w(sp, b'\0' * (4 * words + 4))
        self.uc.reg_write(UC_X86_REG_ESP, sp)
        return sp


def finish(data, name: str, *, provenance, source_paths=None) -> None:
    """finish_vectors for tools/ra2_ai_oracle/<name>.json, refusing output that
    would publish the configured game.exe's SHA-256 (as finish_vectors does
    for gamemd.exe)."""
    def checked():
        payload = data() if callable(data) else data
        meta = provenance() if callable(provenance) else provenance
        digest = hashlib.sha256(image_bytes()).hexdigest()
        if digest in json.dumps([payload, meta]).lower():
            raise OracleError('Refusing to publish a game.exe hash (tools/native_oracle.md, Evidence identity)')
        checked.meta = meta
        return payload

    finish_vectors(checked, HERE / f'{name}.json', provenance=lambda: checked.meta,
                   source_paths={'producer': HERE / f'{name}.py', 'emu': Path(__file__),
                                 **(source_paths or {})})
