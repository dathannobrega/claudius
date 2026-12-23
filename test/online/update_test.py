#!/usr/bin/env python3
"""The real game replaces itself with another one and starts again. Only for macOS: the other systems are in
online/crates/update/tests/replace.rs, with a program that is not the game.

update_test.py <old augustus.app> <new augustus.app> <directory with the original game> <work directory>

Both are built with -DONLINE_UI_SCRIPT=ON, and with -DONLINE_RELEASE=1 and =2.
"""
import functools
import hashlib
import http.server
import os
import shutil
import subprocess
import sys
import threading
import time

FIRST = """wait_window main_menu 30000
wait_window update 20000
wait 300
shot real-offer
wait 300
press update
wait 60000
"""
SECOND = """wait_window logo 30000
click 512 400
wait_window main_menu 30000
wait 2500
expect_window main_menu
shot real-updated
"""
SCRIPTS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "scripts")


def main():
    old, new, game, work = map(os.path.abspath, sys.argv[1:5])
    web, place, home = (os.path.join(work, name) for name in ("web", "place", "home"))
    for directory in (web, place):
        shutil.rmtree(directory, ignore_errors=True)
        os.makedirs(directory)
    os.makedirs(home, exist_ok=True)
    app = os.path.join(place, "My Claudius.app")
    subprocess.run(["ditto", old, app], check=True)
    package = os.path.join(web, "claudius-macos.zip")
    subprocess.run(["ditto", "-c", "-k", "--keepParent", new, package], check=True)
    content = open(package, "rb").read()
    with open(os.path.join(web, "claudius-update.txt"), "w") as manifest:
        manifest.write(f"claudius-update 1\nnumber 2\nfile macos {len(content)} {hashlib.sha256(content).hexdigest()} "
                       "claudius-macos.zip\n")
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=web)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()

    script = os.path.join(work, "script.txt")
    log = os.path.join(work, "log.txt")
    screens = os.path.join(work, "screens")
    os.makedirs(screens, exist_ok=True)
    environment = dict(
        os.environ, HOME=home, CFFIXED_USER_HOME=home, SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy",
        SDL_RENDER_DRIVER="software", CLAUDIUS_UI_SCREENS=screens, CLAUDIUS_UI_SCRIPT=script,
        CLAUDIUS_UPDATE_ADDRESS=f"http://127.0.0.1:{server.server_port}")

    def play(text):
        with open(script, "w") as file:
            file.write(text)
        output = open(log, "w")
        return subprocess.Popen([os.path.join(app, "Contents/MacOS/augustus"), "--windowed", game], env=environment,
                                cwd=home, stdout=output, stderr=output)

    if not os.path.exists(os.path.join(home, "answered")):
        play(open(os.path.join(SCRIPTS, "first-run.txt")).read()).wait(90)
        open(os.path.join(home, "answered"), "w").close()
    shutil.rmtree(screens)
    os.makedirs(screens)
    start = time.time()
    first = play("size 1024 768\nwait_window logo 30000\nclick 512 400\n" + FIRST)
    # it has read its script when there is a picture, and this one is for the game that comes after it
    while not os.path.exists(os.path.join(screens, "real-offer-1024x768.png")) and first.poll() is None:
        time.sleep(0.05)
    with open(script, "w") as file:
        file.write(SECOND)
    offered = time.time()
    code = first.wait(90)
    ended = time.time()
    print(f"the old game ended with {code}, {ended - offered:.1f} s after the question, for {len(content) >> 20} MB")
    picture = os.path.join(screens, "real-updated-1024x768.png")
    while not os.path.exists(picture) and time.time() - start < 120:
        time.sleep(0.2)
    print(f"{time.time() - ended:.1f} s until the new one could be used")
    time.sleep(2)
    is_new = os.path.exists(picture)
    same = subprocess.run(["diff", "-rq", new, app], capture_output=True, text=True).stdout.strip()
    left = sorted(set(os.listdir(place)) - {"My Claudius.app"})
    print(f"the new game started: {is_new}; differences with the new package: {same or 'none'}; left behind: {left}")
    signature = subprocess.run(["codesign", "--verify", "--deep", app], capture_output=True, text=True)
    attributes = subprocess.run(["xattr", app], capture_output=True, text=True).stdout.split()
    print(f"signature: {signature.stderr.strip() or 'good'}; attributes: {attributes}")
    sys.exit(0 if code == 0 and is_new and not same and not left else 1)


main()
