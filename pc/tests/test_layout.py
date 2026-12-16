from fader_console.audio import MASTER, Session
from fader_console.config import Config
from fader_console.layout import collection_matches, resolve


def sess(key, name=None, vol=0.5, muted=False, path=None):
    return Session(key, name or key.split(".")[0].title(), vol, muted, None, path)


def run(cfg, sessions, appeared=None):
    d = {s.key: s for s in sessions}
    first = {s.key: i for i, s in enumerate(sessions)}
    return resolve(cfg, d, first, appeared or {})


def names(page):
    return [None if r is None else r.name for r in page.faders]


def test_default_is_four_apps_then_more_pages():
    # the master volume is on the knob, so the faders start on apps
    cfg = Config()
    s = [sess(MASTER, "Master"), sess("spotify.exe"), sess("discord.exe"), sess("chrome.exe"), sess("obs.exe"),
         sess("vlc.exe")]
    pages = run(cfg, s)
    assert names(pages[0]) == ["Spotify", "Discord", "Chrome", "Obs"]
    assert pages[1].extra and names(pages[1]) == ["Vlc", None, None, None]
    cfg.extra_pages = False
    assert len(run(cfg, s)) == 1


def test_single_app_is_kept_out_of_the_auto_slots_and_waits_when_closed():
    cfg = Config(pages=[{"name": "P", "faders": [{"type": "auto"}, {"type": "app", "app": "spotify.exe"},
                                                  {"type": "auto"}, {"type": "empty"}]}])
    pages = run(cfg, [sess(MASTER), sess("discord.exe"), sess("spotify.exe", vol=0.8)])
    assert names(pages[0]) == ["Discord", "Spotify", None, None]
    assert pages[0].faders[1].keys == ["spotify.exe"] and pages[0].faders[1].volume == 0.8

    cfg.known_apps = {"spotify.exe": {"name": "Spotify", "path": "", "icon": ""}}
    closed = run(cfg, [sess(MASTER), sess("discord.exe")])[0].faders[1]
    assert closed.idle and closed.name == "Spotify" and closed.note == "not running"


def test_joined_apps_share_one_fader():
    cfg = Config(pages=[{"name": "P", "faders": [{"type": "joined", "id": "chat"}, {"type": "auto"},
                                                  {"type": "empty"}, {"type": "empty"}]}],
                 joined=[{"id": "chat", "name": "Chat", "apps": ["discord.exe", "teamspeak.exe"], "color": ""}])
    pages = run(cfg, [sess("discord.exe", vol=0.4, muted=True), sess("teamspeak.exe", vol=0.7, muted=True),
                      sess("spotify.exe")])
    chat = pages[0].faders[0]
    assert chat.name == "Chat" and chat.keys == ["discord.exe", "teamspeak.exe"]
    assert chat.volume == 0.7 and chat.muted                     # loudest member, muted only if all are
    assert names(pages[0])[1] == "Spotify"                      # members aren't repeated on auto faders
    idle = run(cfg, [sess("spotify.exe")])[0].faders[0]
    assert idle.idle and idle.name == "Chat"


def test_collection_follows_the_newest_running_member():
    cfg = Config(pages=[{"name": "P", "faders": [{"type": "collection", "id": "games"}, {"type": "auto"},
                                                  {"type": "auto"}, {"type": "empty"}]}])
    steam = "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Game A\\a.exe"
    riot = "C:/Riot Games/VALORANT/live/VALORANT.exe"
    s = [sess("discord.exe"), sess("a.exe", "Game A", path=steam), sess("valorant.exe", "Valorant", path=riot)]
    pages = run(cfg, s, appeared={"a.exe": 10.0, "valorant.exe": 20.0})
    game = pages[0].faders[0]
    assert game.name == "Valorant" and game.keys == ["valorant.exe"] and game.note == "Games"
    assert names(pages[0])[1:3] == ["Discord", "Game A"]          # the other game is still reachable

    none = run(cfg, [sess("discord.exe")])[0].faders[0]
    assert none.idle and none.name == "Games" and none.note == "none running"


def test_collection_matching_rules():
    g = {"apps": ["minecraft.exe"], "folders": ["steamapps", "D:\\Games"]}
    assert collection_matches(g, sess("minecraft.exe"))
    assert collection_matches(g, sess("x.exe", path="/home/me/.local/share/Steam/steamapps/common/X/x"))
    assert collection_matches(g, sess("y.exe", path="d:/games/y/y.exe"))
    assert not collection_matches(g, sess("steam.exe", path="C:/Program Files (x86)/Steam/steam.exe"))
    assert not collection_matches(g, sess(MASTER))


def test_hidden_apps_stay_off_auto_faders_but_can_be_assigned():
    cfg = Config(hidden=["system"], pages=[{"name": "P", "faders": [{"type": "auto"}, {"type": "app", "app": "system"},
                                                                     {"type": "empty"}, {"type": "empty"}]}])
    pages = run(cfg, [sess("system", "System"), sess("spotify.exe")])
    assert names(pages[0]) == ["Spotify", "System", None, None]


def test_custom_names_and_broken_settings():
    cfg = Config(names={"spotify.exe": "Music"},
                 pages=[{"name": "P", "faders": [{"type": "joined", "id": "gone"}, {"type": "nonsense"}]}])
    cfg.tidy()
    pages = run(cfg, [sess("spotify.exe")])
    assert names(pages[0]) == [None, None, None, None]
    assert names(pages[1]) == ["Music", None, None, None]
