#!/usr/bin/env python3
"""Runs the client with a script and without any window, see README.md

play.py <build dir> <directory with the original game> <script> [options] [NAME=value...]

  --work DIR      copy of the original game and home of the player, kept for the next time (default: <build dir>/play)
  --screens DIR   where the screenshots go (default: <work>/screens)
  --home DIR      another player on the same copy of the game
  --timeout N     seconds (default 180)
  NAME=value      variables of the environment, such as CLAUDIUS_FAKE_OWN_CITY=1
"""
import argparse
import os
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SHOWN = ("script ", "screenshot ", "cut text ", "stats ", "hint ", "measured ", "the focus ", "names in ", "free area",
         "fake net", " is ", "FAILED", "runtime error",
         "AddressSanitizer", "SUMMARY", "Assertion")


def copy_game(source, target):
    """What the game writes must never reach the original files"""
    final, target = target, f"{target}-{os.getpid()}"  # whoever plays at the same time never sees half a copy
    os.makedirs(target)
    for name in os.listdir(source):
        lower = name.lower()
        if lower in ("555", "wavs", "smk") or lower.endswith((".sg2", ".555", ".eng", ".emp", ".map", ".txt")):
            path = os.path.realpath(os.path.join(source, name))
            # a clone takes no space where the file system can
            if subprocess.run(["cp", "-cR", path, os.path.join(target, name)], stderr=subprocess.DEVNULL).returncode:
                (shutil.copytree if os.path.isdir(path) else shutil.copy)(path, os.path.join(target, name))
    try:
        os.rename(target, final)
    except OSError:
        shutil.rmtree(target)  # another one was faster


def find_program(build):
    for name in ("augustus.app/Contents/MacOS/augustus", "augustus", "augustus.exe"):
        path = os.path.abspath(os.path.join(build, name))
        if os.path.isfile(path):
            return path
    sys.exit(f"there is no game in {build}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("build")
    parser.add_argument("game")
    parser.add_argument("script")
    parser.add_argument("variables", nargs="*")
    parser.add_argument("--work")
    parser.add_argument("--screens")
    parser.add_argument("--home")
    parser.add_argument("--timeout", type=float, default=180)
    options = parser.parse_intermixed_args()

    work = os.path.abspath(options.work or os.path.join(options.build, "play"))
    home = os.path.abspath(options.home or os.path.join(work, "home"))
    screens = os.path.abspath(options.screens or os.path.join(work, "screens"))
    data = os.path.join(work, "game")
    if not os.path.isdir(data):
        copy_game(options.game, data)
    os.makedirs(home, exist_ok=True)
    os.makedirs(screens, exist_ok=True)

    environment = dict(os.environ)
    environment.update(
        HOME=home, CFFIXED_USER_HOME=home, XDG_DATA_HOME=home, SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy",
        SDL_RENDER_DRIVER="software", CLAUDIUS_UI_SCREENS=screens,
        CLAUDIUS_FAKE_ATLAS=os.path.join(ROOT, "online/config/atlas.toml"),
        CLAUDIUS_FAKE_MAP=os.path.join(ROOT, "res/maps/Tripontium.map"))
    environment.update(variable.split("=", 1) for variable in options.variables)

    log = os.path.join(home, "play.log")

    def play(script):
        with open(log, "wb") as output:
            game = subprocess.Popen([find_program(options.build), "--windowed", data],
                                    env=dict(environment, CLAUDIUS_UI_SCRIPT=os.path.abspath(script)), cwd=home,
                                    stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT)
            try:
                return game.wait(options.timeout)
            except subprocess.TimeoutExpired:
                game.kill()
                game.wait()
                return "timeout"

    # the game asks for the folder of the player once for each copy of the game
    answered = os.path.join(home, "answered.txt")
    copies = open(answered).read().splitlines() if os.path.exists(answered) else []
    if data not in copies:
        play(os.path.join(ROOT, "test/online/scripts/first-run.txt"))
        with open(answered, "a") as lines:
            print(data, file=lines)
    code = play(options.script)
    with open(log, errors="replace") as lines:
        for line in lines:
            if any(text in line for text in SHOWN) and not line.startswith(("INFO", "ERROR")):
                print(line.rstrip())
    if code != 0:
        print(f"FAILED: {code}, see {log}")
        sys.exit(1)


main()
