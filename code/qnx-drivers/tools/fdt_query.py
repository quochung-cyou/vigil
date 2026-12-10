#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Read a flattened device tree blob (.dtb) and print nodes and properties.

Written from the Devicetree Specification v0.4, chapter 5 "Flattened
Devicetree (DTB) Format" (https://www.devicetree.org/specifications/), with
the Python standard library only, so a DTB shipped in an image can be read on
any host without dtc.

    fdt_query.py FILE.dtb [PATH_REGEX]   print every node whose path matches
                                         (default: all), one property per line
    fdt_query.py --phandle FILE.dtb N    print the path of the node with phandle N
    fdt_query.py --self-test             encode a tree, decode it, compare

Values print as a string list when every byte is printable text with NUL
separators, otherwise as big-endian 32-bit cells (<0x...>), otherwise as bytes.
The file is only read, never executed.
"""
import re
import struct
import sys

FDT_MAGIC = 0xD00DFEED
FDT_BEGIN_NODE, FDT_END_NODE, FDT_PROP, FDT_NOP, FDT_END = 1, 2, 3, 4, 9


def _align4(n):
    return (n + 3) & ~3


def parse(blob):
    """Return a list of (path, [(prop_name, raw_bytes)...]) in tree order."""
    if len(blob) < 40:
        raise ValueError("too short for an FDT header")
    (magic, totalsize, off_struct, off_strings, _off_rsv, version, _last_comp,
     _boot_cpu, size_strings, size_struct) = struct.unpack(">10I", blob[:40])
    if magic != FDT_MAGIC:
        raise ValueError("bad magic 0x%08x" % magic)
    if totalsize > len(blob):
        raise ValueError("header totalsize %d > file size %d" % (totalsize, len(blob)))
    if version < 17:
        raise ValueError("FDT version %d < 17 is not supported" % version)
    strings = blob[off_strings:off_strings + size_strings]
    pos, end = off_struct, off_struct + size_struct
    stack, nodes = [], []
    while pos < end:
        (tok,) = struct.unpack(">I", blob[pos:pos + 4])
        pos += 4
        if tok == FDT_BEGIN_NODE:
            z = blob.index(b"\0", pos)
            name = blob[pos:z].decode("ascii", "replace")
            pos = _align4(z + 1)
            stack.append(name)
            path = "/" + "/".join(s for s in stack[1:]) if len(stack) > 1 else "/"
            nodes.append((path, []))
        elif tok == FDT_END_NODE:
            stack.pop()
        elif tok == FDT_PROP:
            ln, nameoff = struct.unpack(">II", blob[pos:pos + 8])
            pos += 8
            val = blob[pos:pos + ln]
            pos = _align4(pos + ln)
            z = strings.index(b"\0", nameoff)
            nodes[-1][1].append((strings[nameoff:z].decode("ascii", "replace"), val))
        elif tok == FDT_NOP:
            continue
        elif tok == FDT_END:
            break
        else:
            raise ValueError("bad token 0x%x at 0x%x" % (tok, pos - 4))
    if stack:
        raise ValueError("unterminated node %s" % "/".join(stack))
    return nodes


def fmt(val):
    if not val:
        return "<empty>"
    if val.endswith(b"\0") and all(32 <= b < 127 or b == 0 for b in val) and b"\0\0" not in val[:-1] and val[0] != 0:
        return ", ".join('"%s"' % s.decode() for s in val[:-1].split(b"\0"))
    if len(val) % 4 == 0:
        return "<" + " ".join("0x%x" % c for c in struct.unpack(">%dI" % (len(val) // 4), val)) + ">"
    return "[" + " ".join("%02x" % b for b in val) + "]"


def encode(tree):
    """Encode {name: (props_list, children_list)} for the self-test (root name '')."""
    strings, struct_parts = bytearray(), bytearray()
    offs = {}

    def stroff(s):
        if s not in offs:
            offs[s] = len(strings)
            strings.extend(s.encode() + b"\0")
        return offs[s]

    def node(name, props, children):
        nb = name.encode() + b"\0"
        struct_parts.extend(struct.pack(">I", FDT_BEGIN_NODE) + nb + b"\0" * (_align4(len(nb)) - len(nb)))
        for pname, pval in props:
            struct_parts.extend(struct.pack(">III", FDT_PROP, len(pval), stroff(pname)) + pval)
            struct_parts.extend(b"\0" * (_align4(len(pval)) - len(pval)))
        for c in children:
            node(*c)
        struct_parts.extend(struct.pack(">I", FDT_END_NODE))

    node(*tree)
    struct_parts.extend(struct.pack(">I", FDT_END))
    rsv = b"\0" * 16
    off_rsv = 40
    off_struct = off_rsv + len(rsv)
    off_strings = off_struct + len(struct_parts)
    total = off_strings + len(strings)
    hdr = struct.pack(">10I", FDT_MAGIC, total, off_struct, off_strings, off_rsv, 17, 16, 0,
                      len(strings), len(struct_parts))
    return hdr + rsv + bytes(struct_parts) + bytes(strings)


def self_test():
    cells = struct.pack(">3I", 0, 25, 4)
    tree = ("", [("compatible", b"test,board\0")], [
        ("soc", [("#address-cells", struct.pack(">I", 2))], [
            ("serial@30000", [("compatible", b"arm,pl011\0arm,primecell\0"), ("interrupts", cells),
                              ("phandle", struct.pack(">I", 7)), ("odd", b"\x01\x02\x03")], []),
        ]),
    ])
    nodes = parse(encode(tree))
    paths = [p for p, _ in nodes]
    assert paths == ["/", "/soc", "/soc/serial@30000"], paths
    props = dict(nodes[2][1])
    assert fmt(props["compatible"]) == '"arm,pl011", "arm,primecell"', fmt(props["compatible"])
    assert fmt(props["interrupts"]) == "<0x0 0x19 0x4>", fmt(props["interrupts"])
    assert fmt(props["odd"]) == "[01 02 03]"
    assert find_phandle(nodes, 7) == "/soc/serial@30000"
    try:
        parse(b"\0" * 40)
        raise AssertionError("bad magic accepted")
    except ValueError:
        pass
    print("self-test: OK")


def find_phandle(nodes, n):
    want = struct.pack(">I", n)
    for path, props in nodes:
        for name, val in props:
            if name in ("phandle", "linux,phandle") and val == want:
                return path
    return None


def main(argv):
    if argv[1:2] == ["--self-test"]:
        self_test()
        return 0
    if argv[1:2] == ["--phandle"] and len(argv) == 4:
        with open(argv[2], "rb") as f:
            p = find_phandle(parse(f.read()), int(argv[3], 0))
        print(p if p else "not found")
        return 0 if p else 1
    if len(argv) not in (2, 3):
        print(__doc__.strip())
        return 2
    with open(argv[1], "rb") as f:
        nodes = parse(f.read())
    rx = re.compile(argv[2]) if len(argv) == 3 else None
    for path, props in nodes:
        if rx and not rx.search(path):
            continue
        print(path)
        for name, val in props:
            print("    %s = %s" % (name, fmt(val)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
