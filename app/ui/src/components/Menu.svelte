<script lang="ts">
  // A pop-up menu with submenus. Arrow keys move, Right / Enter open a submenu, Left / Esc
  // close it, Tab or a click outside closes the whole menu.
  import { ChevronRight } from "@lucide/svelte";
  import { onMount, tick } from "svelte";
  import type { Anchor, MenuEntry } from "../lib/menu";
  import AppIcon from "./AppIcon.svelte";
  import Menu from "./Menu.svelte";

  interface Props {
    items: MenuEntry[];
    anchor: Anchor;
    label: string;
    /** close everything (an item was chosen, Tab, a click outside) */
    onclose: () => void;
    /** close just this submenu (Left / Esc), back to its parent */
    onback?: () => void;
    root?: boolean;
  }
  let { items, anchor, label, onclose, onback, root = true }: Props = $props();

  let el: HTMLDivElement | undefined = $state();
  let pos = $state({ left: 0, top: 0 });
  let open = $state<number | null>(null);
  let subAnchor = $state<Anchor>({ left: 0, top: 0 });
  const buttons: HTMLButtonElement[] = $state([]);

  onMount(async () => {
    pos = { left: anchor.left, top: anchor.top };
    await tick();
    if (!el) return;
    const r = el.getBoundingClientRect();
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    let left = anchor.left;
    let top = anchor.top;
    if (left + r.width > vw - 4) left = Math.max(4, (anchor.right ?? vw) - r.width);
    if (top + r.height > vh - 4) top = Math.max(4, (anchor.bottom ?? vh) - r.height);
    pos = { left, top };
    focusIndex(0, 1);
  });

  function enabled(i: number) {
    const e = items[i];
    return !!e && (e.kind === "sub" || (e.kind === "item" && !e.disabled));
  }

  function focusIndex(start: number, dir: 1 | -1) {
    const n = items.length;
    for (let k = 0; k < n; k++) {
      const i = (((start + k * dir) % n) + n) % n;
      if (enabled(i)) {
        buttons[i]?.focus();
        return;
      }
    }
  }

  function current(): number {
    return buttons.findIndex((b) => b === document.activeElement);
  }

  function openSub(i: number) {
    const b = buttons[i];
    if (!b) return;
    const r = b.getBoundingClientRect();
    const box = el?.getBoundingClientRect();
    subAnchor = { left: (box?.right ?? r.right) + 2, top: r.top - 5, right: (box?.left ?? r.left) - 2 };
    open = i;
  }

  function choose(i: number) {
    const e = items[i];
    if (e.kind === "sub") openSub(i);
    else if (e.kind === "item" && !e.disabled) {
      onclose();
      e.onselect();
    }
  }

  function keydown(e: KeyboardEvent) {
    const i = current();
    switch (e.key) {
      case "ArrowDown":
        focusIndex(i + 1, 1);
        break;
      case "ArrowUp":
        focusIndex(i < 0 ? items.length - 1 : i - 1, -1);
        break;
      case "Home":
        focusIndex(0, 1);
        break;
      case "End":
        focusIndex(items.length - 1, -1);
        break;
      case "ArrowRight":
        if (i >= 0 && items[i].kind === "sub") openSub(i);
        break;
      case "ArrowLeft":
        if (!root) onback?.();
        break;
      case "Escape":
        if (root) onclose();
        else onback?.();
        break;
      case "Tab":
        onclose();
        return;
      default:
        return;
    }
    e.preventDefault();
    e.stopPropagation();
  }
</script>

{#if root}
  <!-- a click anywhere else closes the menu -->
  <div class="backdrop" role="presentation" onpointerdown={onclose} oncontextmenu={(e) => { e.preventDefault(); onclose(); }}></div>
{/if}
<div
  bind:this={el}
  class="menu"
  role="menu"
  aria-label={label}
  tabindex="-1"
  style:left="{pos.left}px"
  style:top="{pos.top}px"
  onkeydown={keydown}
>
  {#each items as entry, i (i)}
    {#if entry.kind === "sep"}
      <div class="sep" role="separator"></div>
    {:else if entry.kind === "heading"}
      <div class="heading" role="presentation">{entry.label}</div>
    {:else if entry.kind === "sub"}
      <button
        bind:this={buttons[i]}
        type="button"
        role="menuitem"
        class="entry"
        class:active={open === i}
        aria-haspopup="menu"
        aria-expanded={open === i}
        onclick={() => openSub(i)}
        onpointerenter={() => openSub(i)}
      >
        <span class="text">{entry.label}</span>
        <ChevronRight size={14} aria-hidden="true" />
      </button>
    {:else}
      <button
        bind:this={buttons[i]}
        type="button"
        role="menuitem"
        class="entry"
        disabled={entry.disabled}
        onclick={() => choose(i)}
        onpointerenter={() => {
          open = null;
          buttons[i]?.focus();
        }}
      >
        {#if entry.icon}
          <AppIcon key={entry.icon.key} name={entry.icon.name} color={entry.icon.color} size={20} radius={5} />
        {/if}
        <span class="text">{entry.label}</span>
      </button>
    {/if}
  {/each}
</div>
{#if open !== null && items[open]?.kind === "sub"}
  {@const s = items[open]}
  {#if s.kind === "sub"}
    <Menu
      items={s.items}
      anchor={subAnchor}
      label={s.label}
      root={false}
      {onclose}
      onback={() => {
        const back = open;
        open = null;
        if (back !== null) buttons[back]?.focus();
      }}
    />
  {/if}
{/if}

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 50;
  }

  .menu {
    position: fixed;
    z-index: 51;
    min-width: 200px;
    max-width: 320px;
    max-height: calc(100vh - 16px);
    overflow-y: auto;
    padding: 5px;
    box-sizing: border-box;
    background: var(--raised);
    border: 1px solid var(--raised-border);
    border-radius: 10px;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
    outline: none;
  }

  .entry {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    min-height: 32px;
    padding: 5px 10px;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    font-size: 13px;
    text-align: left;
  }

  .entry .text {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .entry:hover:not(:disabled),
  .entry:focus-visible,
  .entry:focus,
  .entry.active {
    background: #2b3c52;
    outline: none;
  }

  .entry:disabled {
    color: var(--muted);
  }

  .heading {
    padding: 6px 10px 3px;
    color: var(--muted);
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.6px;
    text-transform: uppercase;
  }

  .sep {
    height: 1px;
    margin: 5px 4px;
    background: var(--raised-border);
  }
</style>
