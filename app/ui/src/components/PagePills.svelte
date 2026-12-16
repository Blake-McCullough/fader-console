<script lang="ts">
  // The page pills: click one to edit that page, drag (or Alt + arrow) to reorder,
  // double-click or right-click for Rename / Remove, + to add one.
  import { Plus } from "@lucide/svelte";
  import { api } from "../lib/api";
  import { ask, confirm, inform } from "../lib/dialogs.svelte";
  import { item, type Anchor, type MenuEntry } from "../lib/menu";
  import type { ConfigPage } from "../lib/types";
  import Menu from "./Menu.svelte";

  interface Props {
    pages: ConfigPage[];
    current: number;
    onpick: (index: number) => void;
  }
  let { pages, current, onpick }: Props = $props();

  let menu = $state<{ anchor: Anchor; items: MenuEntry[] } | null>(null);
  let dragging = $state<number | null>(null);
  const pills: HTMLButtonElement[] = $state([]);

  export async function addPage() {
    const name = await ask("Add page", "Name of the page (shown on the console)", `Page ${pages.length + 1}`);
    if (name === null) return;
    const index = await api.addPage(name);
    if (typeof index === "number") onpick(index);
  }

  async function rename(i: number) {
    const name = await ask("Rename page", "Name of the page", pages[i]?.name ?? "");
    if (name !== null && name.trim()) await api.renamePage(i, name);
  }

  async function remove(i: number) {
    if (pages.length <= 1) {
      await inform("Remove page", "There has to be at least one page.");
      return;
    }
    if (await confirm("Remove page", `Remove the page “${pages[i].name}”?`)) {
      await api.removePage(i);
      if (current >= pages.length - 1) onpick(Math.max(0, pages.length - 2));
    }
  }

  function openMenu(i: number, anchor: Anchor) {
    onpick(i);
    menu = {
      anchor,
      items: [item("Rename", () => rename(i)), item("Remove", () => remove(i))],
    };
  }

  function contextmenu(e: MouseEvent, i: number) {
    e.preventDefault();
    const b = pills[i]?.getBoundingClientRect();
    // from the keyboard (menu key) there's no pointer: open under the pill
    const at = e.clientX || e.clientY ? { left: e.clientX, top: e.clientY } : { left: b?.left ?? 0, top: (b?.bottom ?? 0) + 4 };
    openMenu(i, at);
  }

  async function move(from: number, to: number) {
    if (to < 0 || to >= pages.length || from === to) return;
    await api.movePage(from, to);
    onpick(to);
  }

  function keydown(e: KeyboardEvent, i: number) {
    if (e.altKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
      e.preventDefault();
      move(i, i + (e.key === "ArrowLeft" ? -1 : 1));
    } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      const n = (i + (e.key === "ArrowLeft" ? -1 : 1) + pages.length) % pages.length;
      onpick(n);
      pills[n]?.focus();
    } else if (e.key === "F2") {
      e.preventDefault();
      rename(i);
    } else if (e.key === "Delete") {
      e.preventDefault();
      remove(i);
    }
  }
</script>

<div class="pills" role="tablist" aria-label="Pages of faders">
  {#each pages as p, i (i)}
    <button
      bind:this={pills[i]}
      type="button"
      role="tab"
      class="pill"
      class:current={i === current}
      class:dragging={dragging === i}
      aria-selected={i === current}
      tabindex={i === current ? 0 : -1}
      title="Double-click or right-click to rename or remove; drag to reorder"
      draggable="true"
      onclick={() => onpick(i)}
      ondblclick={(e) => {
        const b = (e.currentTarget as HTMLElement).getBoundingClientRect();
        openMenu(i, { left: b.left, top: b.bottom + 4 });
      }}
      oncontextmenu={(e) => contextmenu(e, i)}
      onkeydown={(e) => keydown(e, i)}
      ondragstart={(e) => {
        dragging = i;
        e.dataTransfer?.setData("text/plain", String(i));
      }}
      ondragend={() => (dragging = null)}
      ondragover={(e) => e.preventDefault()}
      ondrop={(e) => {
        e.preventDefault();
        const from = dragging ?? Number(e.dataTransfer?.getData("text/plain"));
        dragging = null;
        if (Number.isInteger(from)) move(from, i);
      }}>{p.name}</button
    >
  {/each}
  <button type="button" class="add" aria-label="Add page" title="Add page" onclick={addPage}>
    <Plus size={16} aria-hidden="true" />
  </button>
</div>
{#if menu}
  <Menu items={menu.items} anchor={menu.anchor} label="Page" onclose={() => (menu = null)} />
{/if}

<style>
  .pills {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    height: 43px;
    padding: 4px;
    box-sizing: border-box;
    background: var(--card);
    border: 1px solid var(--card-border);
    border-radius: 13px;
    max-width: 100%;
    overflow-x: auto;
  }

  .pill {
    height: 33px;
    padding: 0 15px;
    border: none;
    border-radius: 9px;
    background: transparent;
    color: var(--muted);
    font-size: 14px;
    font-weight: 500;
    white-space: nowrap;
  }

  .pill:hover {
    color: var(--text);
  }

  .pill.current {
    background: #282f39;
    color: var(--text);
    font-weight: 600;
  }

  .pill.dragging {
    opacity: 0.5;
  }

  .add {
    width: 40px;
    height: 33px;
    border: none;
    border-radius: 9px;
    background: transparent;
    color: var(--muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .add:hover {
    color: var(--text);
    background: #1f242c;
  }
</style>
