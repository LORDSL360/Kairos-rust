#!/bin/sh
# Lists every Rust package compiled into the programs with its licence and address.
cd "$(dirname "$0")/.."
cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-gnu | python3 -c '
import json, sys
m = json.load(sys.stdin)
own = set(m["workspace_members"])
for p in sorted((p for p in m["packages"] if p["id"] not in own), key=lambda p: p["name"]):
    print("%s %s  %s  %s" % (p["name"], p["version"], p["license"] or "see its repository", p["repository"] or ""))
' > licenses/rust-crates.txt
