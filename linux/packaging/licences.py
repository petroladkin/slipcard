#!/usr/bin/env python3
"""Prints the licence texts of the Rust crates inside the Linux binary, read
from the sources that cargo built from. Run in linux/ after cargo build."""
import json
import os
import subprocess
import sys
from pathlib import Path

# Crates published without their licence text; it is kept next to this script.
KEPT = {"gtk4-layer-shell": "gtk4-layer-shell-rs.txt", "gtk4-layer-shell-sys": "gtk4-layer-shell-rs.txt"}
NAMES = ("licen", "copying", "copyright", "notice", "unlicense")


def shipped(metadata):
    """The packages that end up in the binary: no build or test dependencies."""
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    root = metadata["resolve"]["root"]
    seen, todo = set(), [root]
    while todo:
        for dep in nodes[todo.pop()]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]) and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                todo.append(dep["pkg"])
    return sorted((packages[i] for i in seen - {root}), key=lambda p: (p["name"], p["version"]))


def texts(package):
    if package["name"] in KEPT:
        return [(Path(__file__).parent / KEPT[package["name"]]).read_text().strip()]
    folder = Path(package["manifest_path"]).parent
    return [f.read_text(errors="replace").strip() for f in sorted(folder.rglob("*"))
            if f.is_file() and f.suffix not in (".rs", ".toml", ".py") and f.name.lower().startswith(NAMES)]


def main():
    cargo = os.environ.get("CARGO", "cargo")
    metadata = json.loads(subprocess.run(
        [cargo, "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-unknown-linux-gnu"],
        check=True, stdout=subprocess.PIPE).stdout)
    packages = shipped(metadata)
    users = {}
    print("Slipcard contains these Rust crates:\n")
    for p in packages:
        licence = p["license"] or sys.exit(f"licences.py: {p['name']} names no licence")
        print(f"- {p['name']} {p['version']}: {licence}; {', '.join(p['authors']) or 'see its repository'}")
        found = texts(p)
        # The text of Apache-2.0 comes with the package anyway, as LICENSE.
        if not found and "Apache-2.0" not in licence:
            sys.exit(f"licences.py: {p['name']} ({licence}) comes without its text; add it to KEPT")
        for text in found:
            users.setdefault(text, []).append(f"{p['name']} {p['version']}")
    for text, names in users.items():
        print(f"\n{'=' * 78}\n{', '.join(names)}\n{'=' * 78}\n\n{text}")


if __name__ == "__main__":
    main()
