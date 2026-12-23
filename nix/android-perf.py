"""Times the installed app on an emulator (nix run .#android-perf).

usage: android-perf.py <serial> <package> <directory for screenshots>
"""

import pathlib
import re
import statistics
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

serial, pkg, shots = sys.argv[1:]
shots = pathlib.Path(shots)
shots.mkdir(parents=True, exist_ok=True)


def adb(*args, binary=False):
    out = subprocess.run(["adb", "-s", serial, *args], capture_output=True, check=True).stdout
    return out if binary else out.decode(errors="replace")


def shell(command):
    return adb("shell", command)


def shot(name):
    (shots / f"{name}.png").write_bytes(adb("exec-out", "screencap", "-p", binary=True))


def millis(text):
    """`+1s234ms` or `+234ms`."""
    s, ms = re.search(r"\+(?:(\d+)s)?(\d+)ms", text).groups()
    return int(s or 0) * 1000 + int(ms)


def cold_start():
    shell(f"am force-stop {pkg}")
    time.sleep(1)
    adb("logcat", "-c")
    shell(f"am start -W -n {pkg}/.MainActivity")
    first = full = None
    for _ in range(100):
        for line in adb("logcat", "-d", "-s", "ActivityTaskManager:I").splitlines():
            if pkg in line and "Displayed" in line:
                first = millis(line)
            if pkg in line and "Fully drawn" in line:
                full = millis(line)
        if first is not None and full is not None:
            return first, full
        time.sleep(0.1)
    raise SystemExit("the app never drew its tasks")


def nodes():
    """(resource id, centre x, centre y) of what is on the screen."""
    for _ in range(5):
        shell("uiautomator dump /sdcard/perf.xml")
        text = shell("cat /sdcard/perf.xml")
        if text.startswith("<?xml"):
            break
        time.sleep(0.5)
    found = []
    for node in ET.fromstring(text).iter("node"):
        x0, y0, x1, y1 = map(int, re.findall(r"\d+", node.get("bounds")))
        found.append((node.get("resource-id"), (x0 + x1) // 2, (y0 + y1) // 2))
    return found


def ui_times(text):
    """Median and slowest time of the app's own thread per frame (input,
    composition, layout, recording), without the emulator's drawing."""
    times = []
    for block in text.split("---PROFILEDATA---")[1::2]:
        head, *rows = [line.rstrip(",").split(",") for line in block.split()]
        start, end = head.index("HandleInputStart"), head.index("SyncQueued")
        times += [(int(r[end]) - int(r[start])) / 1e6 for r in rows if r[0] == "0"]
    if not times:
        return "?"
    return f"{statistics.median(times):.1f} (most {max(times):.1f})"


def frames(name, act):
    time.sleep(1)
    shell(f"dumpsys gfxinfo {pkg} reset")
    act()
    time.sleep(1)
    text = shell(f"dumpsys gfxinfo {pkg} framestats")

    def value(label):
        found = re.search(rf"^{re.escape(label)}: (\d+)(?:ms)?(?: \(([\d.]+)%\))?", text, re.M)
        return found.groups() if found else ("?", None)

    total = value("Total frames rendered")[0]
    percentiles = " | ".join(value(f"{n}th percentile")[0] for n in (50, 90, 95, 99))
    print(f"| {name} | {total} | {percentiles} | {value('Janky frames')[1]} % | {ui_times(text)} |", flush=True)


def main():
    cold_start()  # the first after an install isn't like the others
    starts = [cold_start() for _ in range(8)]
    print("\n| Cold start (8 runs) | Median ms | Min–max |\n|---|---:|---|")
    for name, times in zip(("first frame", "tasks on screen"), zip(*starts)):
        print(f"| {name} | {statistics.median(times):.0f} | {min(times)}–{max(times)} |")
    time.sleep(2)
    shot("start")

    print("\n| Frames | Count | p50 ms | p90 | p95 | p99 | Janky | App thread ms |\n|---|---:|---:|---:|---:|---:|---:|---:|")

    def scroll():
        for _ in range(6):
            shell("input swipe 540 1700 540 700 250")
            time.sleep(0.3)
        for _ in range(6):
            shell("input swipe 540 700 540 1700 250")
            time.sleep(0.3)

    frames("scrolling the plan", scroll)
    checks = [n for n in nodes() if n[0].startswith("check:")]
    if not checks:
        raise SystemExit("no task to tick off on the screen")

    def tick():
        for _ in range(8):
            shell(f"input tap {checks[0][1]} {checks[0][2]}")
            time.sleep(0.5)

    frames("ticking 8 tasks off", tick)

    def drag():
        x, y = 540, checks[0][2]
        for to in (y + 700, y + 200, y + 900):
            shell(f"input draganddrop {x} {y} {x} {to} 2000")
            time.sleep(0.5)

    frames("dragging tasks", drag)
    shot("after")
    print(f"\nscreenshots: {shots}")


main()
