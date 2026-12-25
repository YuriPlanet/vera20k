"""ELF debug-input retention, using specified wire layouts."""
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

from tools import _cargo_cache as cache
from tools._cargo_elf import section_names


def elf_image(*names, wide=True, order='<'):
    """An ELF file with these sections beside its null and name sections."""
    names = (b'', b'.shstrtab', *names)
    head, size = (64, 64) if wide else (52, 40)
    strings = b'\0'.join(names) + b'\0'
    table = head + len(strings)
    data = bytearray(table + size * len(names))
    data[:7] = b'\x7fELF' + bytes((2 if wide else 1, 1 if order == '<' else 2, 1))
    struct.pack_into(order + ('Q' if wide else 'I'), data, 40 if wide else 32, table)
    struct.pack_into(order + 'HHH', data, 58 if wide else 46, size, len(names), 1)
    data[head:table] = strings
    at = 0
    for index, name in enumerate(names):
        extent = (head, len(strings)) if index == 1 else (0, 0)
        struct.pack_into(order + ('IIQQQQ' if wide else 'IIIIII'), data, table + index * size,
                         at, 3 if index == 1 else 0, 0, 0, *extent)
        at += len(name) + 1
    return data


class ElfTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.binary = Path(temporary.name) / 'libgame.so'

    def inspect(self, data):
        self.binary.write_bytes(data)
        with patch.object(cache.shutil, 'which', return_value=None):
            return cache._dependencies(self.binary)

    def test_a_file_without_debug_information_needs_no_readelf_and_depends_on_nothing(self):
        for wide in (True, False):
            for order in '<>':
                with self.subTest(wide=wide, order=order):
                    data = elf_image(b'.text', b'.dynsym', b'.comment', wide=wide, order=order)
                    self.assertEqual(self.inspect(data), set())
                    self.assertEqual(section_names(self.binary),
                                     {b'', b'.shstrtab', b'.text', b'.dynsym', b'.comment'})

    def test_a_file_with_debug_sections_still_needs_readelf(self):
        for name in (b'.debug_info', b'.zdebug_info', b'.debug_info.dwo', b'.gnu_debuglink',
                     b'.gnu_debugdata', b'.debug_gdb_scripts', b'.stab', b'.gdb_index'):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, 'requires GNU readelf'):
                self.inspect(elf_image(b'.text', name))

    def test_an_unusual_or_damaged_section_table_still_needs_readelf(self):
        good = elf_image(b'.text')
        table, = struct.unpack_from('<Q', good, 40)
        changes = {
            'class': (4, 'B', 3), 'order': (5, 'B', 0), 'table before file': (40, '<Q', 0),
            'table past end': (40, '<Q', len(good)), 'entry size': (58, '<H', 40),
            'no sections': (60, '<H', 0), 'extended count': (60, '<H', 0xff00),
            'no names': (62, '<H', 0), 'names past count': (62, '<H', 3),
            'name past strings': (table + 128, '<I', 999),
            'names not strings': (table + 64 + 4, '<I', 1),
            'names past end': (table + 64 + 24, '<Q', len(good)),
            'names without end': (table + 64 + 32, '<Q', 3),
        }
        damaged = {f'cut to {size}': good[:size] for size in (4, 51, 63)}
        for what, (offset, form, value) in changes.items():
            damaged[what] = bytearray(good)
            struct.pack_into(form, damaged[what], offset, value)
        for what, data in damaged.items():
            with self.subTest(what), self.assertRaisesRegex(ValueError, 'requires GNU readelf'):
                self.inspect(data)


if __name__ == '__main__':
    unittest.main()
