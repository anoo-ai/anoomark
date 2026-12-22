#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (c) 2026 ANOO Intelligence, LLC
"""Check release/requirements.json.

With no argument: every requirement marked met still has its evidence.
With a version (v0.3.0): also, every requirement of its stage is met.
A version from 1.0.0 on needs the "production" requirements too.
"""
import json
import pathlib
import sys

root = pathlib.Path(__file__).resolve().parent.parent
items = json.loads((root / "release/requirements.json").read_text(encoding="utf-8"))["requirements"]
tag = sys.argv[1] if len(sys.argv) > 1 else ""
stages = set()
if tag:
    stages = {"release"} if tag.lstrip("v").startswith("0.") else {"release", "production"}

failed = False
for r in items:
    assert r["stage"] in ("release", "production"), r["id"]
    problems = []
    if r["met"]:
        if not r["evidence"]:
            problems.append("marked met without evidence")
        for e in r["evidence"]:
            f = root / e["file"]
            if not f.is_file():
                problems.append(f"{e['file']} is missing")
            elif e["contains"] not in f.read_text(encoding="utf-8"):
                problems.append(f"{e['file']} no longer has: {e['contains']}")
    elif r["stage"] in stages:
        problems.append("not met")
    failed |= bool(problems)
    mark = "FAIL" if problems else "met " if r["met"] else "open"
    print(f"{mark} [{r['stage']}] {r['id']}: {r['what']}")
    for p in problems:
        print(f"       {p}")

if failed:
    print(f"\n{tag or 'The list'} is blocked by the requirements above (docs/releasing.md).")
sys.exit(failed)
