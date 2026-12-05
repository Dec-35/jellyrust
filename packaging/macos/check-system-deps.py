#!/usr/bin/env python3
"""Check that every library and symbol the app takes from macOS already exists
in the oldest supported macOS, by comparing against that version's SDK stubs.

    check-system-deps.py <JellyRust.app> <MacOSX15.0.sdk>

Weak links are skipped: the system allows those to be missing.
"""
import os
import re
import struct
import sys

SYSTEM = ("/usr/lib/", "/System/")
LOAD_DYLIB, LOAD_WEAK, REEXPORT, LAZY, UPWARD = 0xC, 0x80000018, 0x8000001F, 0x20, 0x80000023


def slices(data):
    """The 64-bit Mach-O images in a file (thin or universal)."""
    if data[:4] == b"\xca\xfe\xba\xbe":
        count = struct.unpack(">I", data[4:8])[0]
        if count > 20:  # a Java class file has the same magic
            return
        for i in range(count):
            offset, size = struct.unpack(">II", data[16 + 20 * i : 24 + 20 * i])
            yield from slices(data[offset : offset + size])
    elif data[:4] == b"\xcf\xfa\xed\xfe":
        yield data


def imports(image):
    """(libraries as (name, weak), strong symbols as (name, library))."""
    commands = struct.unpack("<I", image[16:20])[0]
    position, libraries, table = 32, [], None
    for _ in range(commands):
        command, size = struct.unpack("<II", image[position : position + 8])
        if command in (LOAD_DYLIB, LOAD_WEAK, REEXPORT, LAZY, UPWARD):
            offset = struct.unpack("<I", image[position + 8 : position + 12])[0]
            name = image[position + offset : position + size].split(b"\0")[0].decode()
            libraries.append((name, command == LOAD_WEAK))
        elif command == 0x2:  # LC_SYMTAB
            table = struct.unpack("<IIII", image[position + 8 : position + 24])
        position += size
    symbols = []
    if table:
        start, count, strings, _ = table
        for i in range(count):
            index, kind, _, description, _ = struct.unpack("<IBBHQ", image[start + 16 * i : start + 16 * i + 16])
            undefined_external = kind & 0xE0 == 0 and kind & 0x0E == 0 and kind & 1
            library = description >> 8
            if not undefined_external or description & 0x40 or not 0 < library <= len(libraries):
                continue
            name, weak = libraries[library - 1]
            if not weak and name.startswith(SYSTEM):
                end = image.index(b"\0", strings + index)
                symbols.append((image[strings + index : end].decode(), name))
    return libraries, symbols


def sdk_exports(sdk):
    """Install names and exported symbols of every stub in the SDK."""
    names, symbols = set(), set()
    prefixes = {"objc-classes": ("_OBJC_CLASS_$_", "_OBJC_METACLASS_$_"), "objc-eh-types": ("_OBJC_EHTYPE_$_",),
                "objc-ivars": ("_OBJC_IVAR_$_",)}
    keys = re.compile(r"(?<![\w-])(symbols|weak-symbols|thread-local-symbols|objc-classes|objc-eh-types|objc-ivars):\s*\[(.*?)\]", re.S)
    # Some frameworks (WebKit) are symlinks into System/Cryptexes.
    for top in ("usr/lib", "System/Library", "System/Cryptexes"):
        for root, _, files in os.walk(os.path.join(sdk, top)):
            for file in files:
                if not file.endswith(".tbd"):
                    continue
                with open(os.path.join(root, file), encoding="utf-8", errors="replace") as handle:
                    text = handle.read()
                names.update(re.findall(r"install-name:\s*'?([^'\s]+)'?", text))
                for key, body in keys.findall(text):
                    for item in body.split(","):
                        item = item.strip().strip("'\"")
                        if item:
                            symbols.update(prefix + item for prefix in prefixes.get(key, ("",)))
    return names, symbols


def main(app, sdk):
    names, exported = sdk_exports(sdk)
    if "/usr/lib/libSystem.B.dylib" not in names:
        sys.exit(f"{sdk} doesn't look like a macOS SDK")
    problems, checked = set(), 0
    for root, _, files in os.walk(app):
        for file in files:
            path = os.path.join(root, file)
            if os.path.islink(path):
                continue
            with open(path, "rb") as handle:
                if handle.read(4) not in (b"\xca\xfe\xba\xbe", b"\xcf\xfa\xed\xfe"):
                    continue
                handle.seek(0)
                data = handle.read()
            for image in slices(data):
                checked += 1
                libraries, symbols = imports(image)
                short = os.path.relpath(path, app)
                problems.update(f"{short}: no library {n}" for n, weak in libraries
                                if not weak and n.startswith(SYSTEM) and n not in names)
                problems.update(f"{short}: no symbol {s} ({n})" for s, n in symbols if n in names and s not in exported)
    for line in sorted(problems):
        print(line)
    print(f"checked {checked} binaries against {os.path.basename(sdk)}: {len(problems)} problem(s)")
    sys.exit(1 if problems or not checked else 0)


if __name__ == "__main__":
    main(*sys.argv[1:])
