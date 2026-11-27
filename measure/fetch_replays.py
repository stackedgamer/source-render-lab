#!/usr/bin/env python3
"""Downloads replay files from the SourceJump beta for testing (2026-11-13).

    python3 -I measure/fetch_replays.py 3573 3577          # these runs
    python3 -I measure/fetch_replays.py --latest 10        # the 10 newest runs with a replay
    python3 -I measure/fetch_replays.py --latest 5 --wr    # the 5 newest world records

Files go to data/beta/run<id>.replay (skipped when already there), with
run<id>.json beside each (map, player, style, time). It only reads public
pages of the site (GET /v1/runs and GET /v1/replays/<run id>), sends nothing
about you, and writes only into data/beta/.

A replay renders only if its map is in css/cstrike/maps or in your CS:S
install (custom/<folder>/maps, maps or download/maps; the render copies it over). The list at the end
says which maps are in neither.
"""

import argparse
import json
import os
import sys
import urllib.request

SITE = "https://beta.sourcejump.net"
HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))  # the project root
OUT = os.path.join(HERE, "data", "beta")
MAPS = os.path.join(HERE, "css", "cstrike", "maps")


def have_map(name):
    """In the game folder, or in the CS:S install where a render copies it from
    (custom/<folder>/maps, maps, download/maps)."""
    if os.path.exists(os.path.join(MAPS, name + ".bsp")):
        return True
    cstrike = os.path.join(os.environ.get("CSS_DIR", ""), "cstrike")  # CSS_DIR: the CS:S install
    custom = os.path.join(cstrike, "custom")
    subs = [os.path.join("custom", d, "maps") for d in (os.listdir(custom) if os.path.isdir(custom) else [])]
    return any(os.path.exists(os.path.join(cstrike, s, name + ".bsp"))
               for s in subs + ["maps", os.path.join("download", "maps")])


def get(path):
    req = urllib.request.Request(SITE + path, headers={"User-Agent": "render-lab-test/0.1"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read()


def latest(n, wr):
    """The n newest runs that have a downloadable replay."""
    runs, cursor = [], None
    while len(runs) < n:
        q = f"/v1/runs?limit=100" + ("&records=true" if wr else "") + (f"&cursor={cursor}" if cursor else "")
        page = json.loads(get(q))
        runs += [r for r in page["runs"] if r.get("has_replay")]
        cursor = page.get("next_cursor")
        if not cursor:
            break
    return runs[:n]


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("runs", nargs="*", type=int, help="run ids (the number in a run page's address)")
    ap.add_argument("--latest", type=int, help="the newest N runs with a replay")
    ap.add_argument("--wr", action="store_true", help="with --latest: world records only")
    a = ap.parse_args()
    if not a.runs and not a.latest:
        ap.error("give run ids or --latest N")
    os.makedirs(OUT, exist_ok=True)
    todo = [{"run_id": r} for r in a.runs] + (latest(a.latest, a.wr) if a.latest else [])
    missing = set()
    for run in todo:
        rid = run["run_id"]
        path = os.path.join(OUT, f"run{rid}.replay")
        if not os.path.exists(path):
            try:
                data = get(f"/v1/replays/{rid}")
            except Exception as e:
                print(f"run {rid}: no replay ({e})")
                continue
            with open(path + ".part", "wb") as f:
                f.write(data)
            os.replace(path + ".part", path)
        if "map" in run:
            with open(os.path.join(OUT, f"run{rid}.json"), "w") as f:
                json.dump(run, f, indent=1)
            info = f"{run['map']} · {run['player']['name']} · {run['style']} · {run['time']:.3f} s"
            if not have_map(run["map"]):
                missing.add(run["map"])
                info += " · map missing"
        else:
            info = f"{os.path.getsize(path) // 1024} KB"
        print(f"run {rid}: {os.path.relpath(path, HERE)}  ({info})")
    if missing:
        print(f"\nMaps in neither {os.path.relpath(MAPS, HERE)} nor your CS:S install: " + ", ".join(sorted(missing)))


if __name__ == "__main__":
    sys.exit(main())
