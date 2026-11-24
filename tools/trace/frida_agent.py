#!/usr/bin/env python3
"""Unified Frida agent source builder for tools/trace.

Frida 17 removed the Java/ObjC/Swift bridges from GumJS runtime, so scripts
injected through ``session.create_script()`` no longer get a global ``Java``.
This module compiles a tiny TypeScript entry that pulls in
``frida-java-bridge`` before the hook files when running on Frida 17+.
On Frida 16 and older it simply concatenates the sources as before.

Native-only hooks (Interceptor/Memory) do not need a bridge and are passed
through unchanged on every version.
"""
import os
import re
import tempfile
from typing import Iterable

import frida

HERE = os.path.dirname(os.path.abspath(__file__))


def frida_major() -> int:
    match = re.match(r"(\d+)", getattr(frida, "__version__", "0"))
    return int(match.group(1)) if match else 0


def needs_java_bridge() -> bool:
    return frida_major() >= 17


def _uses_java(source: str) -> bool:
    return re.search(r"\bJava\s*\.", source) is not None


def build_source(*scripts: str, prefix: str = "", inline: Iterable[str] = ()) -> str:
    """Return source ready for ``session.create_script()``.

    Args:
        scripts: hook ``.js`` file paths, loaded in the given order.
        prefix: raw JS prepended to every script (e.g. ``DRIVER_TAG``).
        inline: raw JS fragments appended after all hook files.

    On Frida 17+, sources mentioning ``Java.`` are compiled with
    ``frida-java-bridge`` bundled in. Native-only hooks stay raw.
    """
    prefix = prefix.rstrip() + "\n" if prefix else ""
    fragments = list(inline)
    hook_sources = []
    for path in scripts:
        with open(path, encoding="utf-8") as handle:
            hook_sources.append(handle.read())

    raw = "\n".join(part for part in [prefix] + hook_sources + fragments if part)
    if not needs_java_bridge() or not _uses_java(raw):
        return raw

    # Frida 17+: the bridge must be bundled into the script itself.
    entry_lines = [
        "import Java from 'frida-java-bridge';",
        "void Java;",  # keep the import alive and install the global `Java`
    ]
    for path in scripts:
        rel = os.path.relpath(path, HERE).replace(os.sep, "/")
        if not rel.startswith((".", "/")):
            rel = "./" + rel
        entry_lines.append("import '%s';" % rel)

    body = "\n".join(part for part in [prefix] + fragments if part)
    fd, entry_path = tempfile.mkstemp(prefix="_agent-", suffix=".ts", dir=HERE)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            handle.write("\n".join(entry_lines))
            handle.write("\n")
            handle.write(body)
            handle.write("\n")
        compiler = frida.Compiler()
        # The hook files and inline fragments are plain JS without TS types.
        return compiler.build(
            os.path.basename(entry_path), project_root=HERE, type_check='none')
    finally:
        os.unlink(entry_path)
