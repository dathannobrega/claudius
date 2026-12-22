#!/usr/bin/env python3
"""Chooses the seeds of the atlas so that iron, marble and gold are only found where Rome had its mines and quarries.

What a land produces comes from its map and its seed. This looks for a seed, for each place, with which the land has the
deposits of its region and no others. Scarce resources in few hands are what trade and war are about.

  cargo build --release -p claudius-sim-sys --example simtool
  online/scripts/atlas-deposits.py [--check]

Places where a city exists keep their land for ever: do not run it on the atlas of an empire with players.
"""

import argparse
import math
import re
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ATLAS = ROOT / "online/config/atlas.toml"
SIMTOOL = ROOT / "online/target/release/examples/simtool"
MAPS = ROOT / "res/maps"
LAND_PREFIX = "land:"  # the others are files

IRON, MARBLE, GOLD = 10, 11, 12
NAMES = {IRON: "iron", MARBLE: "marble", GOLD: "gold"}
SCARCE = set(NAMES)

# resource, longitude, latitude, how many of the nearest places have it
DEPOSITS = [
    (IRON, 14.4, 46.7, 4),     # Noricum
    (IRON, -4.0, 43.0, 4),     # Cantabria
    (IRON, 10.6, 43.0, 3),     # Populonia and Elba
    (IRON, 0.4, 51.0, 2),      # the Weald
    (MARBLE, 23.8, 38.0, 4),   # Pentelicus and Paros
    (MARBLE, 30.7, 38.8, 4),   # Docimium
    (MARBLE, 8.6, 36.5, 3),    # Simitthus
    (MARBLE, 10.1, 44.1, 2),   # Luna
    (GOLD, -6.8, 42.4, 3),     # Las Medulas
    (GOLD, 23.1, 46.2, 3),     # Dacia
    (GOLD, 33.5, 25.0, 3),     # Nubia
]

WEST, EAST, NORTH, SOUTH = -12.0, 44.0, 57.0, 22.5  # of the map of the empire, see atlas.toml
BATCH = 24
MAX_SEED = 2000


def read_places():
    places = []
    for block in ATLAS.read_text().split("[[place]]")[1:]:
        fields = dict(re.findall(r'^(\w+) = "?(.*?)"?$', block, re.M))
        places.append({**fields, "id": int(fields["id"]), "seed": int(fields["seed"]),
                       "x": int(fields["x"]), "y": int(fields["y"])})
    return places


def wanted_deposits(places):
    wanted = {place["id"]: set() for place in places}
    for resource, longitude, latitude, count in DEPOSITS:
        def distance(place):
            east = place["x"] / 1000 * (EAST - WEST) + WEST - longitude
            north = NORTH - place["y"] / 1000 * (NORTH - SOUTH) - latitude
            return math.hypot(east * math.cos(math.radians(latitude)), north)
        free = [place for place in places if resource not in wanted[place["id"]]]
        for place in sorted(free, key=distance)[:count]:
            wanted[place["id"]].add(resource)
    return wanted


def survey(land):
    name, seed = land
    path = name if name.startswith(LAND_PREFIX) else MAPS / name
    run = subprocess.run([SIMTOOL, path, "0", "--seed", str(seed)], capture_output=True, text=True, timeout=120)
    found = re.search(r"produces=\[(.*)\]", run.stdout)
    if not found:
        sys.exit(f"simtool cannot read {name}:\n{run.stderr[-500:]}")
    return {int(resource) for resource in found[1].split(",")}


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", action="store_true", help="only see whether the atlas is as it should be")
    check = parser.parse_args().check
    places = read_places()
    wanted = wanted_deposits(places)
    with ThreadPoolExecutor(3) as pool:
        lands = dict(zip([(p["map"], p["seed"]) for p in places],
                         pool.map(survey, [(p["map"], p["seed"]) for p in places])))
        used, tried = set(), {}
        wrong = []
        for place in places:
            land = (place["map"], place["seed"])
            if lands[land] & SCARCE == wanted[place["id"]] and land not in used:
                used.add(land)
            else:
                wrong.append(place)
        if check:
            for place in wrong:
                print(f"{place['name']} has the wrong deposits, or the land of another place")
        for place in [] if check else wrong:
            seed = 1
            while (place["map"], seed) in used or lands.get((place["map"], seed), set()) & SCARCE != wanted[place["id"]] \
                    or (place["map"], seed) not in lands:
                if (place["map"], seed) not in lands:
                    batch = [(place["map"], s) for s in range(seed, seed + BATCH) if (place["map"], s) not in lands]
                    lands.update(zip(batch, pool.map(survey, batch)))
                    continue
                seed += 1
                if seed > MAX_SEED:
                    sys.exit(f"no land of {place['map']} is good for {place['name']}")
            place["seed"] = seed
            used.add((place["map"], seed))

    if not check:
        text = ATLAS.read_text()
        head, *blocks = text.split("[[place]]")
        blocks = [re.sub(r"^seed = .*$", f"seed = {place['seed']}", block, flags=re.M)
                  for block, place in zip(blocks, places)]
        ATLAS.write_text("[[place]]".join([head, *blocks]))
    count = Counter(resource for place in places for resource in lands[place["map"], place["seed"]])
    for resource, name in NAMES.items():
        owners = [p["name"] for p in places if resource in lands[p["map"], p["seed"]]]
        print(f"{name}: {len(owners)} of {len(places)} places: {', '.join(owners)}")
    print("places with each resource:", dict(sorted(count.items())))
    sys.exit(1 if check and wrong else 0)


if __name__ == "__main__":
    main()
