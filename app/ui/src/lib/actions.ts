// Things several pages do: make a group, pick an app, ask for a program name.
import { api, type GroupKind } from "./api";
import { ask } from "./dialogs.svelte";
import { heading, item, sep, type MenuEntry } from "./menu";
import { appChoices, appName, normaliseProgram, programHint } from "./model";
import type { Snapshot } from "./types";

/** Asks for a name and makes a new group; its id, or null when cancelled. */
export async function newGroup(kind: GroupKind, snap: Snapshot): Promise<string | null> {
  const noun = kind === "collection" ? "collection" : "group";
  const groups = kind === "collection" ? snap.config.collections : snap.config.joined;
  const name = await ask(
    `New ${noun}`,
    "Name (shown on the console)",
    kind === "collection" && groups.length === 0 ? "Games" : "",
  );
  if (name === null) return null;
  return await api.createGroup(kind, name);
}

/** Asks for a program by name ("Other program…"); its key, or "" when cancelled. */
export async function askProgram(platform: string): Promise<string> {
  const text = await ask("Add a program", programHint(platform));
  return text === null ? "" : normaliseProgram(text, platform);
}

/** "Playing now" and "Not running" apps, then "Other program…". */
export function appEntries(snap: Snapshot, pick: (key: string) => void, exclude: Iterable<string> = []): MenuEntry[] {
  const cfg = snap.config;
  const { playing, others } = appChoices(snap, exclude);
  const entry = (k: string) => item(appName(cfg, k), () => pick(k), { key: k, name: appName(cfg, k) });
  const out: MenuEntry[] = [];
  if (playing.length) out.push(heading("Playing now"), ...playing.map(entry));
  if (others.length) {
    if (playing.length) out.push(sep);
    out.push(heading("Not running"), ...others.map(entry));
  }
  if (!playing.length && !others.length)
    out.push({ kind: "item", label: "No apps seen yet: play some sound first", disabled: true, onselect: () => {} });
  out.push(sep);
  out.push(
    item("Other program…", async () => {
      const key = await askProgram(snap.platform);
      if (key) pick(key);
    }),
  );
  return out;
}
