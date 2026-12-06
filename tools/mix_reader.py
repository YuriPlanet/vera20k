"""Read entries out of a TS/RA2 MIX archive, encrypted index included.

Pure Python with no dependencies, mirroring the engine's reader
(src/assets/mix_archive.rs, mix_crypto.rs, blowfish.rs, mix_hash.rs):

- A new-format archive starts with a zero u16 and a u16 of flags; flag 0x0002
  (bit 17 of the first u32) means the index is encrypted. The 80 bytes that
  follow are two RSA blocks (Westwood's public key) whose 39-byte plaintexts
  give the 56-byte Blowfish key; the index is Blowfish ECB, big-endian words.
- An entry is (id: i32, offset: u32, size: u32), the offset counted from the
  body, which starts after the (padded) index.
- An id is the CRC-32 of the upper-cased name with Westwood's padding.

The Blowfish tables are the hexadecimal digits of pi, computed here rather
than copied: P[0] is 0x243F6A88.
"""

from __future__ import annotations

import mmap
import struct
import zlib
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path

RSA_MODULUS = int.from_bytes(bytes.fromhex(
    "51BCDA086D39FCE4565160D651713FA2E8AA54FA6682B04AABDD0E6AF8B0C1E6"
    "D1FB4F3DAA437F15"), "big")
RSA_EXPONENT = 65537
FLAG_ENCRYPTED = 0x0002


def crc_engine(data: bytes) -> int:
    """CRC-32 of `data` with Westwood's padding to a 4-byte boundary."""
    residue = len(data) % 4
    if residue:
        data += bytes([residue]) + bytes([data[len(data) - residue]]) * (3 - residue)
    return zlib.crc32(data)


def mix_id(name: str) -> int:
    """The signed 32-bit id a MIX stores for `name` (mix_hash.rs)."""
    crc = crc_engine(name.upper().encode("ascii"))
    return crc - (1 << 32) if crc >= 1 << 31 else crc


def _arctan_inverse(x: int, one: int) -> int:
    total = term = one // x
    x2, n, sign = x * x, 3, -1
    while term:
        term //= x2
        total += sign * (term // n)
        n += 2
        sign = -sign
    return total


@lru_cache(maxsize=1)
def _pi_words() -> list[int]:
    """The first 18 + 1024 32-bit words of pi's fractional hex digits."""
    count = 18 + 4 * 256
    guard = 64
    one = 1 << (32 * count + guard)
    pi = 16 * _arctan_inverse(5, one) - 4 * _arctan_inverse(239, one)
    fraction = (pi - 3 * one) >> guard
    return [(fraction >> (32 * (count - 1 - i))) & 0xFFFFFFFF for i in range(count)]


class Blowfish:
    def __init__(self, key: bytes):
        words = _pi_words()
        self.p = list(words[:18])
        self.s = [list(words[18 + 256 * i:18 + 256 * (i + 1)]) for i in range(4)]
        for i in range(18):
            k = 0
            for j in range(4):
                k = (k << 8) | key[(4 * i + j) % len(key)]
            self.p[i] ^= k
        left = right = 0
        for i in range(0, 18, 2):
            left, right = self._encrypt(left, right)
            self.p[i], self.p[i + 1] = left, right
        for box in self.s:
            for i in range(0, 256, 2):
                left, right = self._encrypt(left, right)
                box[i], box[i + 1] = left, right

    def _f(self, x: int) -> int:
        s = self.s
        h = (s[0][x >> 24] + s[1][(x >> 16) & 0xFF]) & 0xFFFFFFFF
        return ((h ^ s[2][(x >> 8) & 0xFF]) + s[3][x & 0xFF]) & 0xFFFFFFFF

    def _encrypt(self, left: int, right: int) -> tuple[int, int]:
        for i in range(16):
            left ^= self.p[i]
            right ^= self._f(left)
            left, right = right, left
        left, right = right, left
        return left ^ self.p[17], right ^ self.p[16]

    def decrypt(self, data: bytes) -> bytes:
        out = bytearray()
        for at in range(0, len(data), 8):
            left, right = struct.unpack_from(">II", data, at)
            for i in range(17, 1, -1):
                left ^= self.p[i]
                right ^= self._f(left)
                left, right = right, left
            left, right = right, left
            out += struct.pack(">II", left ^ self.p[0], right ^ self.p[1])
        return bytes(out)


def blowfish_key(block: bytes) -> bytes:
    """PKStraw: 39 plaintext bytes from each 40-byte RSA block, first 56 kept."""
    key = bytearray()
    for half in (block[:40], block[40:80]):
        c = int.from_bytes(half, "little")
        m = pow(c, RSA_EXPONENT, RSA_MODULUS) if c < RSA_MODULUS else 1
        key += m.to_bytes(40, "little")[:39]
    return bytes(key[:56])


@dataclass(frozen=True)
class Entry:
    id: int
    offset: int
    size: int


class MixArchive:
    """A MIX file on disk, memory-mapped; entries read as bytes on demand."""

    def __init__(self, path: Path):
        self.path = Path(path)
        self._file = open(self.path, "rb")
        self._map = mmap.mmap(self._file.fileno(), 0, access=mmap.ACCESS_READ)
        self.entries, self.body = self._parse(self._map)

    @staticmethod
    def _parse(data) -> tuple[list[Entry], int]:
        first, flags = struct.unpack_from("<HH", data, 0)
        if first != 0:
            count, at, index = first, 6, None
            index = bytes(data[at:at + 12 * count])
            body = at + 12 * count
        elif flags & FLAG_ENCRYPTED:
            cipher = Blowfish(blowfish_key(bytes(data[4:84])))
            head = cipher.decrypt(bytes(data[84:92]))
            count = struct.unpack_from("<H", head, 0)[0]
            length = (6 + 12 * count + 7) // 8 * 8
            plain = cipher.decrypt(bytes(data[84:84 + length]))
            index = plain[6:6 + 12 * count]
            body = 84 + length
        else:
            count = struct.unpack_from("<H", data, 4)[0]
            index = bytes(data[10:10 + 12 * count])
            body = 10 + 12 * count
        entries = [Entry(*struct.unpack_from("<iII", index, 12 * i)) for i in range(count)]
        for entry in entries:
            if body + entry.offset + entry.size > len(data):
                raise ValueError(f"MIX entry {entry.id:#010x} runs past the file end")
        return entries, body

    def read(self, entry: Entry) -> bytes:
        start = self.body + entry.offset
        return bytes(self._map[start:start + entry.size])

    def close(self) -> None:
        self._map.close()
        self._file.close()


def write_mix(path: Path, entries: list[tuple[int, bytes]]) -> None:
    """Write an unencrypted new-format MIX of (id, bytes) entries, sorted by
    signed id as the game's binary search needs."""
    entries = sorted(entries, key=lambda entry: entry[0])
    ids = [entry_id for entry_id, _ in entries]
    if len(set(ids)) != len(ids):
        raise ValueError("duplicate MIX entry id")
    if len(entries) > 0xFFFF:
        raise ValueError("too many MIX entries")
    index = bytearray()
    offset = 0
    for entry_id, data in entries:
        index += struct.pack("<iII", entry_id, offset, len(data))
        offset += len(data)
    with open(path, "wb") as out:
        out.write(struct.pack("<HHHI", 0, 0, len(entries), offset))
        out.write(index)
        for _, data in entries:
            out.write(data)
