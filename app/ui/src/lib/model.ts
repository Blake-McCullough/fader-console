// What the windows show, worked out from the engine's snapshot: pure functions, no state.
import { sha1Hex } from "./sha1";
import type { Config, FaderState, Group, PageView, Slot, Snapshot } from "./types";

export const MASTER = "master";
export const NUM_FADERS = 4;

const PALETTE = ["3DA5FF", "FF8A3D", "4CD964", "C86BFF", "FFD23D", "FF5A7A", "3DE0D0", "A0A8FF"];

/** Python's round(): halves go to the even number. */
export function pyRound(x: number): number {
  const r = Math.round(x);
  return Math.abs(x % 1) === 0.5 && r % 2 !== 0 ? r - 1 : r;
}

/** A volume 0.0-1.0 as a whole percent. */
export function pct(volume: number): number {
  return Math.max(0, Math.min(100, pyRound(volume * 100)));
}

/** The engine's stable colour for something with no colour of its own ("RRGGBB"). */
export function fallbackColor(key: string): string {
  const n = parseInt(sha1Hex(key).slice(0, 8), 16);
  return PALETTE[n % PALETTE.length];
}

/** An app's name: the one chosen for the console, the one seen, `fallback`, or the key. */
export function appName(cfg: Config | undefined, key: string, fallback = ""): string {
  if (!cfg) return fallback || key;
  return cfg.names[key] || cfg.known_apps[key]?.name || fallback || key;
}

export function slotType(slot: Slot | null | undefined): string {
  return (slot?.type as string) || "empty";
}

export function findGroup(cfg: Config, kind: string, id: string | undefined): Group | undefined {
  const groups = kind === "collection" ? cfg.collections : cfg.joined;
  return groups.find((g) => g.id === id);
}

/** The chip on a channel strip: what kind of thing the fader is set to. */
export function kindChip(cfg: Config, slot: Slot | null, fader: FaderState | null): string {
  const t = slot ? slotType(slot) : (fader?.type ?? "empty");
  switch (t) {
    case "app":
      return "APP";
    case "collection": {
      const g = findGroup(cfg, "collection", slot?.id);
      return (g?.name ?? "Collection").toUpperCase().slice(0, 10);
    }
    case "joined":
      return "JOINED";
    case "auto":
      return "ANY";
    case "master":
      return "MASTER";
    default:
      return "—";
  }
}

function joinedMembers(cfg: Config, g: Group): string {
  return g.apps.length ? g.apps.map((k) => appName(cfg, k)).join(" + ") : g.name;
}

/** What a fader is set to, in words. `short` is the tray flyout's shorter form. */
export function slotDescription(
  cfg: Config,
  slot: Slot | null,
  fader: FaderState | null,
  short = false,
): string {
  const t = slot ? slotType(slot) : (fader?.type ?? "empty");
  let text: string;
  switch (t) {
    case "master":
      text = "Master volume";
      break;
    case "app":
      text = "One app";
      if (fader?.cover && !short) text += " · song cover shown";
      break;
    case "collection": {
      const g = findGroup(cfg, "collection", slot?.id ?? fader?.group_id);
      text = g ? (short ? g.name : `${g.name} collection`) : "Collection: (deleted)";
      break;
    }
    case "joined": {
      const g = findGroup(cfg, "joined", slot?.id ?? fader?.group_id);
      text = g ? (short ? joinedMembers(cfg, g) : `Joined: ${joinedMembers(cfg, g)}`) : "Joined: (deleted)";
      break;
    }
    case "auto":
      text = "Any other app";
      break;
    default:
      text = "";
  }
  if (fader?.idle && fader.note && !short) text = text ? `${text} · ${fader.note}` : fader.note;
  return text;
}

/** The level under a fader: "80%", "Muted", or why it's idle. */
export function levelText(fader: FaderState | null): string {
  if (!fader) return "";
  if (fader.idle) return fader.note || "not running";
  if (fader.muted) return "Muted";
  return `${pct(fader.volume)}%`;
}

/** The name on a strip with nothing on it. */
export function emptyName(slot: Slot | null): string {
  return slotType(slot) === "empty" ? "Nothing" : "Nothing to show";
}

export type Tone = "ok" | "warn" | "off" | "home";

export interface ChipState {
  tone: Tone;
  text: string;
  title: string;
}

function linkName(kind: string): string {
  return kind === "ble" ? "Bluetooth" : "USB";
}

/** The connection chip of the main window. */
export function connectionChip(snap: Snapshot): ChipState {
  const c = snap.connection;
  // the app lets go of the link when the console restarts, so this shows while it's away too
  if (snap.restarting) return { tone: "warn", text: "The console is restarting…", title: snap.status };
  if (c && snap.mode === "home")
    return { tone: "home", text: "Console is in smart home mode", title: snap.status };
  if (c) {
    const title = [c.description, c.firmware ? `firmware ${c.firmware}` : ""].filter(Boolean).join(" · ");
    return { tone: "ok", text: `Connected over ${linkName(c.kind)}`, title };
  }
  if (snap.status.startsWith("Looking") || snap.status.startsWith("Console disconnected"))
    return { tone: "warn", text: "Looking for the console…", title: snap.status };
  return { tone: "off", text: "No console found", title: snap.status };
}

/** The flyout's status line under its title. */
export function flyoutStatus(snap: Snapshot): ChipState {
  const chip = connectionChip(snap);
  if (chip.tone !== "ok" || !snap.connection) return chip;
  const n = snap.pages.length;
  return { ...chip, text: `${linkName(snap.connection.kind)} · page ${snap.page + 1} of ${n}` };
}

/** "The console is showing: Main (page 1 of 2) · 1 extra page of other apps" */
export function whereLine(snap: Snapshot): string {
  const extra = snap.pages.filter((p) => p.extra).length;
  let text: string;
  if (snap.attached && snap.pages.length) {
    const shown = snap.pages[Math.min(snap.page, snap.pages.length - 1)].name;
    text = `The console is showing: ${shown} (page ${snap.page + 1} of ${snap.pages.length})`;
  } else {
    text = "The console isn't connected. You can still set things up.";
  }
  if (extra) text += ` · ${extra} extra page${extra > 1 ? "s" : ""} of other apps`;
  return text;
}

export function knobHint(cfg: Config): string {
  return cfg.knob === "pages" ? "Turn the knob to flip pages" : "Press and turn the knob to flip pages";
}

/** A program name as typed: lower case, and on Windows `.exe` added when there's no extension. */
export function normaliseProgram(text: string, platform: string): string {
  let key = text.trim().toLowerCase();
  if (platform === "windows" && key && !key.includes(".")) key += ".exe";
  return key;
}

export function programHint(platform: string): string {
  return platform === "windows"
    ? "The program's file name, as Task Manager shows it under Details, e.g. valorant.exe"
    : "The program's name, e.g. spotify or firefox";
}

/** Known apps split into the ones playing now and the rest, each sorted by name. */
export function appChoices(snap: Snapshot, exclude: Iterable<string> = []) {
  const cfg = snap.config;
  const skip = new Set(exclude);
  const running = new Set(snap.sessions.map((s) => s.key));
  const keys = Object.keys(cfg.known_apps).filter((k) => !skip.has(k));
  const byName = (a: string, b: string) => {
    const x = appName(cfg, a).toLowerCase();
    const y = appName(cfg, b).toLowerCase();
    return x < y ? -1 : x > y ? 1 : 0;
  };
  return {
    playing: keys.filter((k) => running.has(k)).sort(byName),
    others: keys.filter((k) => !running.has(k)).sort(byName),
  };
}

/** Where a group is used: "On Main → fader 3, Streaming → fader 1", or how to put it on one. */
export function usedOn(cfg: Config, kind: string, id: string): string {
  const places: string[] = [];
  for (const p of cfg.pages)
    p.faders.forEach((f, i) => {
      if (slotType(f) === kind && f.id === id) places.push(`${p.name} → fader ${i + 1}`);
    });
  return places.length
    ? `On ${places.join(", ")}`
    : "Not on a fader yet: choose it under Faders → Change…";
}

/** "Running now: Valorant" (a collection) or "Running now: Discord, TeamSpeak" (joined). */
export function runningNow(snap: Snapshot, kind: string, g: Group): string {
  const cfg = snap.config;
  if (kind === "collection") {
    const key = snap.collections_running[g.id];
    const s = snap.sessions.find((x) => x.key === key);
    return key ? `Running now: ${appName(cfg, key, s?.name)}` : "Running now: none";
  }
  const running = new Set(snap.sessions.map((s) => s.key));
  const on = g.apps.filter((k) => running.has(k)).map((k) => appName(cfg, k));
  return `Running now: ${on.length ? on.join(", ") : "none"}`;
}

/** The pages the main window edits (not the "More apps" ones) with what they show now. */
export function editablePage(snap: Snapshot, index: number): PageView | null {
  const p = snap.pages[index];
  return p && !p.extra ? p : null;
}

/** Running apps that aren't on page `page` (hidden ones left out), and where they are. */
export function alsoPlaying(snap: Snapshot): { heading: string; apps: { key: string; name: string; volume: number; muted: boolean }[] } {
  const here = new Set(
    (snap.pages[snap.page]?.faders ?? []).flatMap((f) => f.fader?.keys ?? []),
  );
  const hidden = new Set(snap.config.hidden.map((h) => h.toLowerCase()));
  const apps = snap.sessions
    .filter((s) => s.key !== MASTER && !here.has(s.key) && !hidden.has(s.key))
    .map((s) => ({ key: s.key, name: appName(snap.config, s.key, s.name), volume: s.volume, muted: s.muted }));
  // which other pages they're on (-1: not on a fader)
  const pageOf = (key: string) =>
    snap.pages.findIndex((p, i) => i !== snap.page && p.faders.some((f) => f.fader?.keys.includes(key)));
  const where = apps.map((a) => pageOf(a.key));
  const pages = [...new Set(where.filter((w) => w >= 0))].sort((a, b) => a - b).map((w) => w + 1);
  let heading = "ALSO PLAYING";
  if (where.every((w) => w < 0)) heading += " · NOT ON A FADER";
  else if (where.every((w) => w >= 0))
    heading += pages.length === 1 ? ` · ON PAGE ${pages[0]}` : ` · ON PAGES ${pages.join(", ")}`;
  return { heading, apps };
}
