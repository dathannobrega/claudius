#!/usr/bin/env python3
"""Turns the cities of a TEST server into grown ones, so that a load test has something to simulate.

  cargo build --release -p claudius-sim-sys --features testkit --example citygen
  online/scripts/populate.py --psql "docker exec -i claudius-online-pg psql -U postgres -d DATABASE" [--months N] [--garrison N]

Stop the server first. Every city that exists, or the one of `--only`, loses its past and becomes one of a few cities built by `citygen`, one per
map. They have far more people than they can feed, `citygen` helps them every day and the server does not: in some minutes
most of them leave, so a measurement comes right after this. Never do this to an empire with players: it asks for the name of the database again.
"""

import argparse
import shlex
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CITYGEN = ROOT / "online/target/release/examples/citygen"
SIMTOOL = ROOT / "online/target/release/examples/simtool"


def build(city, months, garrison, directory):
    path = Path(directory) / f"{city[0]}.clsn"
    land = city[1] if city[1].startswith("land:") else ROOT / "res/maps" / city[1]
    command = [CITYGEN, land, path, "--seed", "3", "--months", str(months)]
    if garrison is not None:
        command += ["--garrison", str(garrison)]
    run = subprocess.run(command, capture_output=True, text=True)
    if run.returncode:
        print(f"{city[1]}: no city, {run.stderr.strip().splitlines()[-1:]}", file=sys.stderr)
        return None
    data = path.read_bytes()
    packed = subprocess.run(["zstd", "-q", "-3", "-c"], input=data, capture_output=True, check=True).stdout
    print(f"{city[1]}: {run.stdout.strip()}, {len(packed) // 1024} KB")
    return int.from_bytes(data[16:20], "little"), packed


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--psql", required=True, help="command that runs SQL from its standard input")
    parser.add_argument("--months", type=int, default=12)
    parser.add_argument("--garrison", type=int, help="complete legions of each city, for wars. The other forts are empty. In half "
                        "of the cities nobody can leave: the generator builds all around the forts")
    parser.add_argument("--only", type=int, metavar="CITY", help="only this one, by its number in the table of cities")
    parser.add_argument("--yes", metavar="DATABASE", help="the name of the database, instead of asking for it")
    options = parser.parse_args()
    which = "c.neighbour = 0"  # those that the server governs have no simulation
    if options.only is not None:
        which += f" and c.id = {options.only}"

    def sql(text):
        command = shlex.split(options.psql) + ["-q", "-At", "-v", "ON_ERROR_STOP=1"]
        return subprocess.run(command, input=text, capture_output=True, text=True, check=True).stdout.strip()

    name = sql("select current_database();")
    if (options.yes or input(f"Every city in this database is lost. Write its name ({name}) to go on: ")) != name:
        sys.exit("nothing was changed")
    maps = [line.split("|", 1) for line in sql("select row_number() over (order by map), map from (select distinct "
            f"s.map from cities c join slots s on s.id = c.slot where {which}) as maps;").splitlines()]
    with tempfile.TemporaryDirectory() as directory, ThreadPoolExecutor(3) as pool:
        cities = [city for city in pool.map(lambda m: build(m, options.months, options.garrison, directory), maps) if city]
    if not cities:
        sys.exit("citygen built nothing")
    statements = ["begin;", "create temporary table grown (n int, tick bigint, data bytea);"]
    for number, (tick, data) in enumerate(cities):
        statements.append(f"insert into grown values ({number}, {tick}, decode('{data.hex()}', 'hex'));")
    statements.append(f"""
        create temporary table chosen as select c.id, g.tick, g.data,
            (select sim_build from snapshots s where s.kind = 0 and s.stage = c.id order by tick desc limit 1) as sim_build
            from cities c join grown g on g.n = c.id % {len(cities)} where c.battle is null and {which};
        delete from journal where kind = 0 and stage in (select id from chosen);
        delete from seen_events where kind = 0 and stage in (select id from chosen);
        delete from inbox where kind = 0 and stage in (select id from chosen);
        delete from snapshots where kind = 0 and stage in (select id from chosen);
        insert into snapshots (kind, stage, tick, sim_build, data) select 0, id, tick, sim_build, data from chosen;
        update stages s set confirmed_tick = c.tick, epoch = epoch + 1 from chosen c where s.kind = 0 and s.id = c.id;
        select count(*) || ' cities are grown now' from chosen;
        commit;""")
    print(sql("\n".join(statements)))


if __name__ == "__main__":
    main()
