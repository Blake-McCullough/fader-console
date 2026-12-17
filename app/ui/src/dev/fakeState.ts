// A made-up snapshot like the designs' example (Spotify, Valorant, Discord, Chrome on "Main",
// a second page "Streaming"), for the tests and for trying the windows in a browser.
import { GAME_FOLDERS } from "../lib/folders";
import type { Config, FaderState, PageView, SessionView, Slot, Snapshot } from "../lib/types";

export { GAME_FOLDERS };

export function fakeConfig(): Config {
  return {
    transport: "auto",
    use_bluetooth: true,
    serial_port: "",
    ble_address: "",
    pages: [
      {
        name: "Main",
        faders: [{ type: "app", app: "spotify" }, { type: "collection", id: "games" }, { type: "joined", id: "j1a2b3c" }, { type: "auto" }],
      },
      {
        name: "Streaming",
        faders: [{ type: "app", app: "obs" }, { type: "auto" }, { type: "auto" }, { type: "master" }],
      },
    ],
    extra_pages: true,
    joined: [{ id: "j1a2b3c", name: "Discord", apps: ["discord", "teamspeak"], color: "8F86F0" }],
    collections: [{ id: "games", name: "Games", apps: [], color: "", folders: [...GAME_FOLDERS] }],
    hidden: [],
    names: {},
    colors: { valorant: "E9475B", chrome: "C8822A" },
    known_apps: {
      spotify: { name: "Spotify", path: "/usr/share/spotify/spotify", icon: "spotify-client" },
      valorant: { name: "Valorant", path: "C:/Riot Games/VALORANT/live/VALORANT.exe", icon: "" },
      discord: { name: "Discord", path: "/usr/bin/discord", icon: "discord" },
      teamspeak: { name: "TeamSpeak", path: "/opt/teamspeak/ts3client", icon: "" },
      chrome: { name: "Chrome", path: "/opt/google/chrome/chrome", icon: "google-chrome" },
      steam: { name: "Steam", path: "/usr/bin/steam", icon: "steam" },
      system: { name: "System sounds", path: "", icon: "" },
      obs: { name: "OBS", path: "/usr/bin/obs", icon: "com.obsproject.Studio" },
      firefox: { name: "Firefox", path: "/usr/lib/firefox/firefox", icon: "firefox" },
    },
    buttons: { "5": "previous", "6": "play_pause", "7": "next", "8": "mute_master" },
    knob: "master",
    knob_step: 2,
    show_screens: true,
    live_screens: true,
    poll_interval: 0.3,
    check_updates: true,
    show_covers: true,
    volume_overlay: true,
  };
}

const sessions: SessionView[] = [
  { key: "spotify", name: "Spotify", volume: 0.8, muted: false },
  { key: "valorant", name: "Valorant", volume: 0.5, muted: false },
  { key: "discord", name: "Discord", volume: 0.35, muted: true },
  { key: "teamspeak", name: "TeamSpeak", volume: 0.35, muted: true },
  { key: "chrome", name: "Chrome", volume: 0.7, muted: false },
  { key: "steam", name: "Steam", volume: 0.4, muted: false },
  { key: "system", name: "System sounds", volume: 1.0, muted: false },
];

function f(partial: Partial<FaderState> & { name: string; type: string }): FaderState {
  return {
    label: "",
    keys: [],
    icon_key: null,
    volume: 0,
    muted: false,
    note: "",
    color: "3DA5FF",
    chosen_color: "",
    idle: false,
    group_id: "",
    cover: null,
    ...partial,
  };
}

export function fakeSnapshot(): Snapshot {
  const config = fakeConfig();
  const slots = (i: number): Slot[] => config.pages[i].faders;
  const pages: PageView[] = [
    {
      name: "Main",
      extra: false,
      faders: [
        f({ type: "app", label: "App: Spotify", name: "Spotify", keys: ["spotify"], icon_key: "spotify", volume: 0.8, color: "4CD964", cover: "spotify" }),
        f({ type: "collection", label: "Collection: Games", name: "Valorant", keys: ["valorant"], icon_key: "valorant", volume: 0.5, note: "Games", color: "E9475B", group_id: "games" }),
        f({ type: "joined", label: "Joined: Discord", name: "Discord", keys: ["discord", "teamspeak"], icon_key: "discord", volume: 0.35, muted: true, color: "8F86F0", chosen_color: "8F86F0", group_id: "j1a2b3c" }),
        f({ type: "auto", label: "Any other app", name: "Chrome", keys: ["chrome"], icon_key: "chrome", volume: 0.7, color: "C8822A" }),
      ].map((fader, i) => ({ slot: slots(0)[i], fader })),
    },
    {
      name: "Streaming",
      extra: false,
      faders: [
        f({ type: "app", label: "App: OBS", name: "OBS", icon_key: "obs", note: "not running", idle: true, color: "FF8A3D" }),
        f({ type: "auto", label: "Any other app", name: "Steam", keys: ["steam"], icon_key: "steam", volume: 0.4, color: "3D6A9E" }),
        f({ type: "auto", label: "Any other app", name: "System sounds", keys: ["system"], icon_key: "system", volume: 1.0, color: "6B7280" }),
        f({ type: "master", label: "Master volume", name: "Master", keys: ["master"], icon_key: "master", volume: 0.6, color: "3DA5FF" }),
      ].map((fader, i) => ({ slot: slots(1)[i], fader })),
    },
  ];
  return {
    status: "Connected over USB (/dev/ttyACM0) · firmware 0.3.0",
    connection: { kind: "usb", description: "USB (/dev/ttyACM0)", firmware: "0.3.0" },
    mode: "pc",
    attached: true,
    console_version: "0.3.0",
    pages,
    page: 0,
    sessions,
    master: { key: "master", name: "Master", volume: 0.6, muted: false },
    console_settings: {
      backlight: "120",
      mainScreen: "0",
      mainInvert: "0",
      mainFlip: "0",
      faderInvert: "1",
      ledCount: "8",
      ledBrightness: "40",
      encSteps: "4",
      bluetooth: "1",
      autoUpdate: "1",
      haUrl: "http://ha:8123",
      haToken: "1",
      hiddenAreas: "garage",
      faderReverse: "2",
      encReverse: "0",
      wifiSsid: "Home",
      wifiPass: "1",
    },
    console_info: { ha: "online", wifi: "Home", ip: "10.0.0.5", update: "Up to date (0.4.1)" },
    settings_loaded: true,
    areas: [
      { id: "kitchen", hidden: false, name: "Kitchen" },
      { id: "garage", hidden: true, name: "Garage" },
    ],
    restarting: false,
    update: { available: false, version: null, busy: false, message: "", can_install: true },
    console_update: null,
    console_latest: null,
    audio_backend: "fake",
    config,
    platform: "linux",
    icons: [],
    collections_running: { games: "valorant" },
    autostart: false,
  };
}

/** A song cover for the made-up Spotify (like the design's). */
export const FAKE_COVER =
  "data:image/svg+xml;base64," +
  btoa(
    `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">` +
      `<rect width="64" height="64" fill="#F2B33D"/><circle cx="18" cy="46" r="22" fill="#E85A1A"/>` +
      `<circle cx="49" cy="15" r="11" fill="#1F2A44"/></svg>`,
  );
