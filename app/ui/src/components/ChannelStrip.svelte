<script lang="ts">
  // One fader of the page being edited: its screen, what it's set to, the fader itself, mute
  // and "Change".
  import { ChevronDown } from "@lucide/svelte";
  import { appEntries, newGroup } from "../lib/actions";
  import { api } from "../lib/api";
  import { item, sep, sub, type MenuEntry } from "../lib/menu";
  import {
    emptyName,
    kindChip,
    levelText,
    pct,
    slotDescription,
    slotType,
  } from "../lib/model";
  import { showGroup } from "../lib/nav.svelte";
  import type { FaderState, ScreenFrame, Slot, Snapshot } from "../lib/types";
  import Fader from "./Fader.svelte";
  import FaderTile from "./FaderTile.svelte";
  import MenuButton from "./MenuButton.svelte";
  import MuteButton from "./MuteButton.svelte";

  interface Props {
    snap: Snapshot;
    /** the page being edited */
    page: number;
    index: number;
    slot: Slot;
    fader: FaderState | null;
    onConsole: boolean;
    frame?: ScreenFrame;
  }
  let { snap, page, index, slot, fader, onConsole, frame }: Props = $props();
  const n = $derived(index + 1);
  const name = $derived(fader ? fader.name : emptyName(slot));
  const desc = $derived(slotDescription(snap.config, slot, fader));
  const level = $derived(
    fader ? levelText(fader) : slotType(slot) === "auto" ? "no other apps playing" : "",
  );
  const active = $derived(!!fader && !fader.idle);

  function set(s: Slot) {
    api.setSlot(page, index, s);
  }

  async function makeGroup(kind: "joined" | "collection") {
    const id = await newGroup(kind, snap);
    if (id) {
      await api.setSlot(page, index, { type: kind, id });
      showGroup(kind, id);
    }
  }

  function entries(): MenuEntry[] {
    const cfg = snap.config;
    const groups = (kind: "joined" | "collection", label: string): MenuEntry[] => {
      const list = (kind === "joined" ? cfg.joined : cfg.collections).map((g) =>
        item(g.name, () => set({ type: kind, id: g.id })),
      );
      return [...list, ...(list.length ? [sep] : []), item(label, () => makeGroup(kind))];
    };
    return [
      item("Master volume", () => set({ type: "master" }), { key: "master", name: "Master" }),
      item("Any other app (fills in by itself)", () => set({ type: "auto" })),
      sub("One app", appEntries(snap, (k) => set({ type: "app", app: k }))),
      sub("Joined apps", groups("joined", "New joined group…")),
      sub("Collection", groups("collection", "New collection…")),
      sep,
      item("Nothing", () => set({ type: "empty" })),
    ];
  }
</script>

<section class="card strip" class:on-console={onConsole} aria-label="Fader {n}">
  <header>
    <span class="title">FADER {n}</span>
    <span class="chip">{kindChip(snap.config, slot, fader)}</span>
  </header>
  <div class="tile"><FaderTile {n} {fader} {frame} /></div>
  <div class="name" title={name}>{name}</div>
  <div class="desc" title={desc}>{desc}</div>
  <div class="track">
    <Fader
      value={active && fader ? pct(fader.volume) : 0}
      color={fader?.color ?? "4A505B"}
      muted={fader?.muted}
      disabled={!active}
      label="Fader {n}: {name}"
      onchange={(v) => api.setFromWindow(page, index, v)}
    />
  </div>
  <div class="level" class:grey={!active || fader?.muted} class:small={!active}>{level}</div>
  <div class="buttons">
    <MuteButton
      muted={!!fader?.muted && active}
      disabled={!active}
      label={fader?.muted ? `Unmute ${name}` : `Mute ${name}`}
      onclick={() => fader && api.toggleMute(fader.keys)}
    />
    <MenuButton entries={entries} label="Change fader {n}" class="raised change">
      Change <ChevronDown size={15} aria-hidden="true" />
      <span class="visually-hidden">fader {n}</span>
    </MenuButton>
  </div>
</section>

<style>
  .strip {
    display: flex;
    flex-direction: column;
    align-items: center;
    min-width: 0;
  }

  .strip.on-console {
    border-color: var(--accent);
  }

  header {
    align-self: stretch;
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 20px;
  }

  .title {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 1px;
    color: var(--muted);
  }

  .tile {
    margin-top: 13px;
  }

  .name {
    margin-top: 11px;
    max-width: 100%;
    font-size: 17px;
    font-weight: 600;
    line-height: 24px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .desc {
    max-width: 100%;
    min-height: 17px;
    font-size: 12px;
    line-height: 17px;
    color: var(--muted);
    text-align: center;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .track {
    margin-top: 13px;
  }

  .level {
    margin-top: 13px;
    height: 34px;
    font-family: var(--display);
    font-size: 26px;
    font-weight: 600;
    line-height: 34px;
    white-space: nowrap;
  }

  .level.grey {
    color: #8a919c;
  }

  .level.small {
    font-size: 16px;
  }

  .buttons {
    margin-top: 15px;
    align-self: stretch;
    display: flex;
    gap: 8px;
  }

  .buttons :global(.change) {
    flex: 1;
    min-width: 0;
    gap: 7px;
  }
</style>
