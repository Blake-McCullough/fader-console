"""Makes controller_trace.json: random runs of the Python app's controller, step by step, with
every line it sent. The Rust controller replays the same steps and must send the same lines
(controller.rs, test `same_lines_as_the_python_controller`).

Run from the repository root:  python3 app/src-tauri/tests/fixtures/gen_controller_trace.py
"""
import asyncio
import json
import random
import sys
import types
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "pc"))
sys.dont_write_bytecode = True          # leave pc/ as it is

from fader_console import controller as ctl  # noqa: E402
from fader_console.audio import MASTER, AudioBackend, Session  # noqa: E402
from fader_console.config import Config  # noqa: E402
from fader_console.icons import IconStore  # noqa: E402

POOL = [
    ("spotify.exe", "Spotify", None),
    ("discord.exe", "Discord", None),
    ("chrome.exe", "Chrome", None),
    ("firefox.exe", "Firefox", "C:/Program Files/Mozilla Firefox/firefox.exe"),
    ("obs64.exe", "Obs64", None),
    ("system", "System", None),
    ("cool.exe", "Cool", "D:\\SteamLibrary\\steamapps\\common\\Cool\\cool.exe"),
    ("valorant.exe", "Valorant", "C:/Riot Games/VALORANT/live/VALORANT.exe"),
    ("teams.exe", "Teams", None),
    ("vlc.exe", "VLC media player", None),
]
VOLUMES = [0.0, 0.005, 0.015, 0.125, 0.245, 0.3, 0.5, 0.555, 0.565, 0.8, 0.995, 1.0]


class FakeAudio(AudioBackend):
    def __init__(self):
        self.items = {}

    def sessions(self):
        return [Session(s.key, s.name, s.volume, s.muted, None, s.path) for s in self.items.values()]

    def set_volume(self, key, volume):
        self.items[key].volume = volume

    def set_mute(self, key, muted):
        self.items[key].muted = muted


def random_config(rnd):
    slots = [{"type": "master"}, {"type": "auto"}, {"type": "auto"}, {"type": "empty"},
             {"type": "app", "app": "spotify.exe"}, {"type": "app", "app": "teams.exe"},
             {"type": "joined", "id": "j1"}, {"type": "collection", "id": "games"},
             {"type": "collection", "id": "c1"}, {"type": "joined", "id": "gone"}]
    pages = [{"name": f"P{i}", "faders": [rnd.choice(slots) for _ in range(4)]}
             for i in range(rnd.randint(0, 3))]
    return {
        "pages": pages,
        "extra_pages": rnd.random() < 0.7,
        "joined": [{"id": "j1", "name": "Chat", "apps": ["discord.exe", "teams.exe"],
                    "color": rnd.choice(["", "FF0000", "#00ff00", "zz"])}],
        "collections": [
            {"id": "games", "name": "Games", "apps": [], "color": "",
             "folders": ["steamapps", "Riot Games"]},
            {"id": "c1", "name": "Browsers", "apps": ["chrome.exe", "firefox.exe"], "color": "",
             "folders": []},
        ],
        "hidden": rnd.choice([[], ["system"], ["system", "obs64.exe"]]),
        "names": rnd.choice([{}, {"spotify.exe": "Music"}]),
        "colors": rnd.choice([{}, {"master": "123456", "chrome.exe": "abcdef"}]),
        "knob": rnd.choice(["master", "master", "pages"]),
        "knob_step": rnd.choice([0, 1, 2, 5, 25]),
        "buttons": {"5": "previous", "6": "play_pause", "7": "next", "8": "mute_master",
                    "9": "page_next", "10": "page_previous"},
    }


def random_step(rnd):
    r = rnd.random()
    if r < 0.25:
        return {"refresh": True}
    if r < 0.35:
        key, name, path = rnd.choice(POOL)
        return {"session": key, "name": name, "path": path, "volume": rnd.choice(VOLUMES),
                "muted": rnd.random() < 0.3, "present": rnd.random() < 0.8}
    if r < 0.45:
        return {"master": rnd.choice(VOLUMES), "muted": rnd.random() < 0.2}
    if r < 0.5:
        return {"advance": rnd.choice([0.2, 0.5, 0.9, 1.0, 1.5])}
    if r < 0.85:
        line = rnd.choice([
            f"FADER {rnd.randint(0, 5)} {rnd.randint(-5, 110)}",
            f"ENC {rnd.randint(-4, 4)}",
            f"ENCP {rnd.randint(-2, 2)}",
            "ENCBTN",
            f"BTN {rnd.randint(1, 11)} {rnd.randint(0, 1)}",
            "HELLO FaderConsole 0.4.0 4",
            f"MODE {rnd.choice(['pc', 'home'])}",
            "NEEDICON 1234abcd",
            "fader 2 50",
        ])
        return {"line": line}
    if r < 0.9:
        return {"window": [rnd.randint(-1, 3), rnd.randint(-1, 4), rnd.randint(-10, 110)]}
    if r < 0.95:
        return {"page": rnd.randint(-1, 4)}
    if r < 0.98:
        return {"mute": rnd.sample([k for k, _, _ in POOL] + [MASTER], 2)}
    return {"knob": rnd.choice(["master", "pages"])}


async def run(seed):
    rnd = random.Random(seed)
    cfg = random_config(rnd)
    fake = FakeAudio()
    fake.items[MASTER] = Session(MASTER, "Master", rnd.choice(VOLUMES), False)
    for key, name, path in rnd.sample(POOL, rnd.randint(0, 7)):
        fake.items[key] = Session(key, name, rnd.choice(VOLUMES), rnd.random() < 0.2, None, path)
    start = [[s.key, s.name, s.volume, s.muted, s.path] for s in fake.items.values()]
    now = [1000.0]
    ctl.time = types.SimpleNamespace(monotonic=lambda: now[0])
    ctl.media.press = lambda action: True
    store = IconStore()
    for key, _, _ in POOL:
        store.add_image(key, None)
    store.add_image(MASTER, None)
    c = ctl.Controller(ctl.AudioRunner(lambda: fake), Config(**cfg), store)
    sent = []

    async def send(line):
        sent.append(line)
    c.attach(send)
    steps = [{"refresh": True}] + [random_step(rnd) for _ in range(60)]
    out = []
    last_volumes = None
    for st in steps:
        sent.clear()
        if "refresh" in st:
            await c.refresh()
        elif "session" in st:
            key = st["session"]
            if st["present"]:
                fake.items[key] = Session(key, st["name"], st["volume"], st["muted"], None, st["path"])
            else:
                fake.items.pop(key, None)
        elif "master" in st:
            fake.items[MASTER].volume = st["master"]
            fake.items[MASTER].muted = st["muted"]
        elif "advance" in st:
            now[0] += st["advance"]
        elif "line" in st:
            await c.handle_line(st["line"])
        elif "window" in st:
            await c.set_from_window(*st["window"])
        elif "page" in st:
            await c.go_to_page(st["page"])
        elif "mute" in st:
            await c.toggle_mute(st["mute"])
        elif "knob" in st:
            c.config.knob = st["knob"]
        record = {"step": st, "sent": list(sent), "page": c.page}
        volumes = {k: [round(s.volume, 9), s.muted] for k, s in fake.items.items()}
        if volumes != last_volumes:          # the PC's volumes, only when they changed
            record["audio"] = last_volumes = volumes
        out.append(record)
    c.audio.close()
    return {"seed": seed, "config": cfg, "audio": start, "steps": out}


def main():
    runs = []
    for seed in range(30):
        runs.append(asyncio.run(run(seed)))
    path = Path(__file__).with_name("controller_trace.json")
    text = "[\n" + ",\n".join(json.dumps(r, separators=(",", ":")) for r in runs) + "\n]\n"
    path.write_text(text, encoding="utf-8")
    print(f"wrote {path} ({sum(len(r['steps']) for r in runs)} steps)")


if __name__ == "__main__":
    main()
