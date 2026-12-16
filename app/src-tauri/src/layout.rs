//! Works out what every fader controls right now, from the pages set up in the settings.
//!
//! Pure logic, no I/O: given the settings and the programs currently making sound, returns pages
//! of 4 [`Resolved`] faders.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde::Serialize;

use crate::audio::{Session, MASTER};
use crate::config::{Config, Group, NUM_FADERS};

/// What one fader controls right now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Resolved {
    /// master / app / joined / collection / auto
    #[serde(rename = "type")]
    pub slot_type: String,
    /// What it's set to, for the settings window ("Collection: Games").
    pub label: String,
    /// Shown on the console.
    pub name: String,
    /// Programs it controls right now (empty = idle).
    pub keys: Vec<String>,
    /// Program whose icon is shown.
    pub icon_key: Option<String>,
    pub volume: f64,
    pub muted: bool,
    /// Small text under the level bar.
    pub note: String,
    /// "RRGGBB" chosen for the group / app, or "" for the icon's colour.
    pub color: String,
    pub group_id: String,
}

impl Resolved {
    fn new(slot_type: &str, label: String, name: String, color: String) -> Resolved {
        Resolved {
            slot_type: slot_type.into(),
            label,
            name,
            keys: vec![],
            icon_key: None,
            volume: 0.0,
            muted: false,
            note: String::new(),
            color,
            group_id: String::new(),
        }
    }

    /// Set up, but nothing to control right now (e.g. no game running).
    pub fn idle(&self) -> bool {
        self.keys.is_empty()
    }

    /// Changes when the fader shows something else.
    pub fn ident(&self) -> String {
        let what = if self.keys.is_empty() {
            self.icon_key.clone().unwrap_or_default()
        } else {
            self.keys.join(",")
        };
        format!("{}:{}:{}", self.slot_type, self.group_id, what)
    }

    fn combine(mut self, members: &[&Session]) -> Resolved {
        self.keys = members.iter().map(|m| m.key.clone()).collect();
        if !members.is_empty() {
            self.volume = members
                .iter()
                .map(|m| m.volume)
                .fold(f64::NEG_INFINITY, f64::max);
            self.muted = members.iter().all(|m| m.muted);
        }
        self
    }
}

/// One page of the console.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Page {
    pub name: String,
    pub faders: Vec<Option<Resolved>>,
    /// Made up of left-over apps, not one of the pages from the settings.
    pub extra: bool,
}

/// `path` lower case with `/` for `\` and no `/` at the end.
fn norm(path: &str) -> String {
    path.replace('\\', "/")
        .to_lowercase()
        .trim_end_matches('/')
        .to_string()
}

/// Whether a program belongs to a collection: listed by key, or inside one of its folders.
pub fn collection_matches(group: &Group, s: &Session) -> bool {
    if s.key == MASTER {
        return false;
    }
    if group.apps.iter().any(|a| a.to_lowercase() == s.key) {
        return true;
    }
    let path = norm(s.path.as_deref().unwrap_or(""));
    if path.is_empty() {
        return false;
    }
    group
        .folders
        .iter()
        .flatten()
        .any(|f| !f.is_empty() && path.contains(&norm(f)))
}

/// The running member: the one that started most recently if several are (ties: by key).
pub fn collection_pick<'a>(
    group: &Group,
    sessions: &'a IndexMap<String, Session>,
    hidden: &HashSet<String>,
    appeared: &HashMap<String, f64>,
) -> Option<&'a Session> {
    let when = |s: &Session| appeared.get(&s.key).copied().unwrap_or(0.0);
    sessions
        .values()
        .filter(|s| !hidden.contains(&s.key) && collection_matches(group, s))
        .fold(None, |best: Option<&Session>, s| match best {
            Some(b) if (when(b), &b.key) >= (when(s), &s.key) => Some(b),
            _ => Some(s),
        })
}

pub fn resolve(
    cfg: &Config,
    sessions: &IndexMap<String, Session>,
    first_seen: &HashMap<String, usize>,
    appeared: &HashMap<String, f64>,
) -> Vec<Page> {
    let hidden: HashSet<String> = cfg.hidden.iter().map(|h| h.to_lowercase()).collect();
    let mut claimed: HashSet<String> = HashSet::new();
    let mut pages: Vec<Page> = Vec::new();
    let mut autos: Vec<(usize, usize)> = Vec::new();

    let app_slot = |key: &str, slot_type: &str| -> Resolved {
        let s = sessions.get(key);
        let name = cfg.app_name(key, s.map_or(key, |s| s.name.as_str()));
        let label = if slot_type == "auto" {
            "Any other app".to_string()
        } else {
            format!("App: {name}")
        };
        let color = cfg.colors.get(key).cloned().unwrap_or_default();
        let mut r = Resolved::new(slot_type, label, name, color);
        r.icon_key = Some(key.to_string());
        if s.is_none() {
            r.note = "not running".into();
        }
        r.combine(&s.into_iter().collect::<Vec<_>>())
    };

    for (pi, p) in cfg.pages.iter().enumerate() {
        let mut row: Vec<Option<Resolved>> = Vec::new();
        for (fi, slot) in p.faders.iter().take(NUM_FADERS).enumerate() {
            let r = match slot.kind() {
                "master" => {
                    let s = sessions.get(MASTER);
                    claimed.insert(MASTER.into());
                    let color = cfg.colors.get(MASTER).cloned().unwrap_or_default();
                    Some(
                        Resolved::new("master", "Master volume".into(), "Master".into(), color)
                            .combine(&s.into_iter().collect::<Vec<_>>()),
                    )
                }
                "app" => slot.app_key().map(|key| {
                    claimed.insert(key.clone());
                    app_slot(&key, "app")
                }),
                "joined" => slot
                    .group_id()
                    .and_then(|id| cfg.group("joined", id))
                    .map(|g| {
                        let members: Vec<&Session> =
                            g.apps.iter().filter_map(|a| sessions.get(a)).collect();
                        let mut r = Resolved::new(
                            "joined",
                            format!("Joined: {}", g.name),
                            g.name.clone(),
                            g.color.clone(),
                        );
                        r.group_id = g.id.clone();
                        let mut r = r.combine(&members);
                        r.icon_key = match members.first() {
                            Some(m) => Some(m.key.clone()),
                            None => g.apps.first().cloned(),
                        };
                        if members.is_empty() {
                            r.note = "not running".into();
                        }
                        claimed.extend(members.iter().map(|m| m.key.clone()));
                        r
                    }),
                "collection" => slot
                    .group_id()
                    .and_then(|id| cfg.group("collection", id))
                    .map(|g| {
                        let s = collection_pick(g, sessions, &hidden, appeared);
                        let mut r = Resolved::new(
                            "collection",
                            format!("Collection: {}", g.name),
                            g.name.clone(),
                            g.color.clone(),
                        );
                        r.group_id = g.id.clone();
                        r.note = if s.is_some() {
                            g.name.clone()
                        } else {
                            "none running".into()
                        };
                        if let Some(s) = s {
                            r.name = cfg.app_name(&s.key, &s.name);
                            r.icon_key = Some(s.key.clone());
                            if r.color.is_empty() {
                                r.color = cfg.colors.get(&s.key).cloned().unwrap_or_default();
                            }
                            claimed.insert(s.key.clone());
                        }
                        r.combine(&s.into_iter().collect::<Vec<_>>())
                    }),
                "auto" => {
                    autos.push((pi, fi));
                    None
                }
                _ => None,
            };
            row.push(r);
        }
        row.resize(NUM_FADERS, None);
        let name = if p.name.is_empty() {
            format!("Page {}", pi + 1)
        } else {
            p.name.clone()
        };
        pages.push(Page {
            name,
            faders: row,
            extra: false,
        });
    }

    let mut queue: Vec<&String> = sessions
        .keys()
        .filter(|k| *k != MASTER && !claimed.contains(*k) && !hidden.contains(*k))
        .collect();
    queue.sort_by_key(|k| (first_seen.get(*k).copied().unwrap_or(1 << 30), *k));
    let mut queue = queue.into_iter();
    for (pi, fi) in autos {
        if let Some(key) = queue.next() {
            pages[pi].faders[fi] = Some(app_slot(key, "auto"));
        }
    }
    if cfg.extra_pages {
        let rest: Vec<&String> = queue.collect();
        for chunk in rest.chunks(NUM_FADERS) {
            let mut row: Vec<Option<Resolved>> =
                chunk.iter().map(|k| Some(app_slot(k, "auto"))).collect();
            row.resize(NUM_FADERS, None);
            pages.push(Page {
                name: "More apps".into(),
                faders: row,
                extra: true,
            });
        }
    }
    if pages.is_empty() {
        pages.push(Page {
            name: "Volume".into(),
            faders: vec![None; NUM_FADERS],
            extra: false,
        });
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Page as PageCfg, Slot};
    use serde_json::json;

    /// A session named like the Python tests' `sess()`: "spotify.exe" -> "Spotify".
    fn sess(key: &str) -> Session {
        let stem = key.split('.').next().unwrap_or("");
        let mut name = String::new();
        for (i, c) in stem.chars().enumerate() {
            if i == 0 {
                name.extend(c.to_uppercase());
            } else {
                name.extend(c.to_lowercase());
            }
        }
        Session::new(key, &name, 0.5, false)
    }

    fn named(key: &str, name: &str) -> Session {
        Session {
            name: name.into(),
            ..sess(key)
        }
    }

    fn vol(mut s: Session, v: f64, muted: bool) -> Session {
        s.volume = v;
        s.muted = muted;
        s
    }

    fn run(cfg: &Config, sessions: &[Session], appeared: &[(&str, f64)]) -> Vec<Page> {
        let d: IndexMap<String, Session> = sessions
            .iter()
            .map(|s| (s.key.clone(), s.clone()))
            .collect();
        let first: HashMap<String, usize> = sessions
            .iter()
            .enumerate()
            .map(|(i, s)| (s.key.clone(), i))
            .collect();
        let appeared = appeared.iter().map(|(k, t)| (k.to_string(), *t)).collect();
        resolve(cfg, &d, &first, &appeared)
    }

    fn names(page: &Page) -> Vec<Option<&str>> {
        page.faders
            .iter()
            .map(|r| r.as_ref().map(|r| r.name.as_str()))
            .collect()
    }

    fn pages(v: serde_json::Value) -> Vec<PageCfg> {
        serde_json::from_value(v).unwrap()
    }

    fn groups(v: serde_json::Value) -> Vec<Group> {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn test_default_is_four_apps_then_more_pages() {
        // the master volume is on the knob, so the faders start on apps
        let mut cfg = Config::default();
        let s = [
            named(MASTER, "Master"),
            sess("spotify.exe"),
            sess("discord.exe"),
            sess("chrome.exe"),
            sess("obs.exe"),
            sess("vlc.exe"),
        ];
        let p = run(&cfg, &s, &[]);
        assert_eq!(
            names(&p[0]),
            [
                Some("Spotify"),
                Some("Discord"),
                Some("Chrome"),
                Some("Obs")
            ]
        );
        assert!(p[1].extra);
        assert_eq!(names(&p[1]), [Some("Vlc"), None, None, None]);
        cfg.extra_pages = false;
        assert_eq!(run(&cfg, &s, &[]).len(), 1);
    }

    #[test]
    fn test_single_app_is_kept_out_of_the_auto_slots_and_waits_when_closed() {
        let mut cfg = Config {
            pages: pages(json!([{"name": "P", "faders": [
                {"type": "auto"}, {"type": "app", "app": "spotify.exe"},
                {"type": "auto"}, {"type": "empty"}]}])),
            ..Config::default()
        };
        let p = run(
            &cfg,
            &[
                sess(MASTER),
                sess("discord.exe"),
                vol(sess("spotify.exe"), 0.8, false),
            ],
            &[],
        );
        assert_eq!(names(&p[0]), [Some("Discord"), Some("Spotify"), None, None]);
        let spotify = p[0].faders[1].as_ref().unwrap();
        assert_eq!(spotify.keys, ["spotify.exe"]);
        assert_eq!(spotify.volume, 0.8);

        cfg.known_apps = serde_json::from_value(
            json!({"spotify.exe": {"name": "Spotify", "path": "", "icon": ""}}),
        )
        .unwrap();
        let p = run(&cfg, &[sess(MASTER), sess("discord.exe")], &[]);
        let closed = p[0].faders[1].as_ref().unwrap();
        assert!(closed.idle() && closed.name == "Spotify" && closed.note == "not running");
    }

    #[test]
    fn test_joined_apps_share_one_fader() {
        let cfg = Config {
            pages: pages(json!([{"name": "P", "faders": [
                {"type": "joined", "id": "chat"}, {"type": "auto"},
                {"type": "empty"}, {"type": "empty"}]}])),
            joined: groups(json!([{"id": "chat", "name": "Chat",
                                   "apps": ["discord.exe", "teamspeak.exe"], "color": ""}])),
            ..Config::default()
        };
        let p = run(
            &cfg,
            &[
                vol(sess("discord.exe"), 0.4, true),
                vol(sess("teamspeak.exe"), 0.7, true),
                sess("spotify.exe"),
            ],
            &[],
        );
        let chat = p[0].faders[0].as_ref().unwrap();
        assert!(chat.name == "Chat" && chat.keys == ["discord.exe", "teamspeak.exe"]);
        assert!(chat.volume == 0.7 && chat.muted); // loudest member, muted only if all are
        assert_eq!(names(&p[0])[1], Some("Spotify")); // members aren't repeated on auto faders
        let p = run(&cfg, &[sess("spotify.exe")], &[]);
        let idle = p[0].faders[0].as_ref().unwrap();
        assert!(idle.idle() && idle.name == "Chat");
    }

    #[test]
    fn test_collection_follows_the_newest_running_member() {
        let cfg = Config {
            pages: pages(json!([{"name": "P", "faders": [
                {"type": "collection", "id": "games"}, {"type": "auto"},
                {"type": "auto"}, {"type": "empty"}]}])),
            ..Config::default()
        };
        let steam = r"C:\Program Files (x86)\Steam\steamapps\common\Game A\a.exe";
        let riot = "C:/Riot Games/VALORANT/live/VALORANT.exe";
        let s = [
            sess("discord.exe"),
            named("a.exe", "Game A").with_path(steam),
            named("valorant.exe", "Valorant").with_path(riot),
        ];
        let p = run(&cfg, &s, &[("a.exe", 10.0), ("valorant.exe", 20.0)]);
        let game = p[0].faders[0].as_ref().unwrap();
        assert!(game.name == "Valorant" && game.keys == ["valorant.exe"] && game.note == "Games");
        // the other game is still reachable
        assert_eq!(names(&p[0])[1..3], [Some("Discord"), Some("Game A")]);

        let p = run(&cfg, &[sess("discord.exe")], &[]);
        let none = p[0].faders[0].as_ref().unwrap();
        assert!(none.idle() && none.name == "Games" && none.note == "none running");
    }

    #[test]
    fn test_collection_matching_rules() {
        let g = Group {
            id: String::new(),
            name: String::new(),
            apps: vec!["minecraft.exe".into()],
            color: String::new(),
            folders: Some(vec!["steamapps".into(), r"D:\Games".into()]),
        };
        assert!(collection_matches(&g, &sess("minecraft.exe")));
        assert!(collection_matches(
            &g,
            &sess("x.exe").with_path("/home/me/.local/share/Steam/steamapps/common/X/x")
        ));
        assert!(collection_matches(
            &g,
            &sess("y.exe").with_path("d:/games/y/y.exe")
        ));
        assert!(!collection_matches(
            &g,
            &sess("steam.exe").with_path("C:/Program Files (x86)/Steam/steam.exe")
        ));
        assert!(!collection_matches(&g, &sess(MASTER)));
    }

    #[test]
    fn test_hidden_apps_stay_off_auto_faders_but_can_be_assigned() {
        let cfg = Config {
            hidden: vec!["system".into()],
            pages: pages(json!([{"name": "P", "faders": [
                {"type": "auto"}, {"type": "app", "app": "system"},
                {"type": "empty"}, {"type": "empty"}]}])),
            ..Config::default()
        };
        let p = run(&cfg, &[named("system", "System"), sess("spotify.exe")], &[]);
        assert_eq!(names(&p[0]), [Some("Spotify"), Some("System"), None, None]);
    }

    #[test]
    fn test_custom_names_and_broken_settings() {
        let mut cfg = Config {
            names: [("spotify.exe".to_string(), "Music".to_string())]
                .into_iter()
                .collect(),
            pages: pages(json!([{"name": "P", "faders": [
                {"type": "joined", "id": "gone"}, {"type": "nonsense"}]}])),
            ..Config::default()
        };
        cfg.tidy();
        assert_eq!(cfg.pages[0].faders.len(), 4);
        assert_eq!(cfg.pages[0].faders[1], Slot::empty());
        let p = run(&cfg, &[sess("spotify.exe")], &[]);
        assert_eq!(names(&p[0]), [None, None, None, None]);
        assert_eq!(names(&p[1]), [Some("Music"), None, None, None]);
    }

    #[test]
    fn untidied_pages_are_padded_and_named() {
        // the same as layout.py for settings that never went through tidy()
        let cfg = Config {
            pages: pages(json!([{"faders": [{"type": "master"}, {"type": "nonsense"}]}])),
            ..Config::default()
        };
        let p = run(&cfg, &[named(MASTER, "Master")], &[]);
        assert_eq!(p[0].name, "Page 1");
        assert_eq!(names(&p[0]), [Some("Master"), None, None, None]);
        assert_eq!(p[0].faders[0].as_ref().unwrap().ident(), "master::master");
        let cfg = Config {
            pages: vec![],
            ..Config::default()
        };
        let p = run(&cfg, &[named(MASTER, "Master")], &[]);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].name, "Volume");
    }
}
