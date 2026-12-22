#!/usr/bin/env python3
"""Writes src/online/image_groups.c: the first image id of each group of the original game, and the size of that image.

The server runs without the files of the game, but some rules look at these numbers. Only needed again if the table has
to change, and it never does: the files are from 1998.

image-groups.py <folder of Caesar 3> > src/online/image_groups.c
"""
import pathlib
import struct
import sys

NUM_GROUPS = 300
GROUPS_OFFSET = 80
ENTRIES_OFFSET = 20680
ENTRY_SIZE = 64
SIZE_OFFSET = 20


def read(path):
    data = path.read_bytes()
    groups = []
    for first in struct.unpack_from(f"<{NUM_GROUPS}H", data, GROUPS_OFFSET):
        width, height = struct.unpack_from("<2H", data, ENTRIES_OFFSET + ENTRY_SIZE * first + SIZE_OFFSET)
        groups.append((first, width, height) if first else (0, 0, 0))
    return groups


def main():
    folder = pathlib.Path(sys.argv[1])
    climates = [read(folder / name) for name in ("C3.sg2", "C3_North.sg2", "C3_south.sg2")]
    if any([[g[0] for g in c] != [g[0] for g in climates[0]] for c in climates]):
        sys.exit("The groups depend on the climate")
    groups = climates[0]
    while not groups[-1][0]:
        groups.pop()
    print('#include "image_groups.h"\n')
    print("// Written by online/scripts/image-groups.py. The same in the three climates\n")
    print("const image_group_info IMAGE_GROUPS[NUM_IMAGE_GROUPS] = {")
    for start in range(0, len(groups), 6):
        print("    " + " ".join("{%d, %d, %d}," % g for g in groups[start:start + 6]))
    print("};")


main()
