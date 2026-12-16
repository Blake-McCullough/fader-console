<script lang="ts" generics="T extends { id: string; label: string; iconKey?: string | null }">
  // A list to pick from: click (Ctrl / Shift for more than one when `multi`), or Up / Down and
  // Space with the keyboard.
  import type { Snippet } from "svelte";
  import AppIcon from "./AppIcon.svelte";

  interface Props {
    items: T[];
    selected: string[];
    label: string;
    multi?: boolean;
    empty?: string;
    onselect: (ids: string[]) => void;
    row?: Snippet<[T]>;
  }
  let { items, selected, label, multi = false, empty = "", onselect, row }: Props = $props();
  let active = $state(0);
  let anchor = 0;
  const uid = Math.random().toString(36).slice(2, 8);

  function pick(i: number, e: MouseEvent | KeyboardEvent | null) {
    active = i;
    const id = items[i]?.id;
    if (id === undefined) return;
    if (multi && e && (e.ctrlKey || e.metaKey)) {
      onselect(selected.includes(id) ? selected.filter((s) => s !== id) : [...selected, id]);
      anchor = i;
    } else if (multi && e && e.shiftKey) {
      const [a, b] = [Math.min(anchor, i), Math.max(anchor, i)];
      onselect(items.slice(a, b + 1).map((x) => x.id));
    } else {
      onselect([id]);
      anchor = i;
    }
  }

  function keydown(e: KeyboardEvent) {
    if (!items.length) return;
    let i = active;
    if (e.key === "ArrowDown") i = Math.min(items.length - 1, active + 1);
    else if (e.key === "ArrowUp") i = Math.max(0, active - 1);
    else if (e.key === "Home") i = 0;
    else if (e.key === "End") i = items.length - 1;
    else if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      pick(active, multi ? ({ ctrlKey: true } as KeyboardEvent) : null);
      return;
    } else return;
    e.preventDefault();
    if (multi && e.shiftKey) pick(i, e);
    else pick(i, null);
  }

  $effect(() => {
    const i = items.findIndex((x) => selected.includes(x.id));
    if (i >= 0 && !selected.includes(items[active]?.id ?? "")) active = i;
  });
</script>

<ul
  class="listbox"
  role="listbox"
  tabindex="0"
  aria-label={label}
  aria-multiselectable={multi}
  aria-activedescendant={items.length ? `${uid}-${active}` : undefined}
  onkeydown={keydown}
>
  {#each items as it, i (it.id)}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <li
      id="{uid}-{i}"
      role="option"
      aria-selected={selected.includes(it.id)}
      class:active={i === active}
      onclick={(e) => pick(i, e)}
    >
      {#if row}
        {@render row(it)}
      {:else}
        {#if it.iconKey !== undefined}
          <AppIcon key={it.iconKey} name={it.label} size={24} radius={6} />
        {/if}
        <span class="label">{it.label}</span>
      {/if}
    </li>
  {:else}
    {#if empty}<li class="empty" role="presentation">{empty}</li>{/if}
  {/each}
</ul>

<style>
  .listbox {
    list-style: none;
    margin: 0;
    padding: 5px;
    box-sizing: border-box;
    overflow-y: auto;
    background: var(--raised);
    border: 1px solid var(--raised-border);
    border-radius: 10px;
    outline: none;
  }

  .listbox:focus-visible {
    border-color: var(--accent);
  }

  li {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 34px;
    padding: 4px 10px;
    border-radius: 7px;
    cursor: pointer;
    font-size: 14px;
  }

  li:hover {
    background: #242a33;
  }

  li[aria-selected="true"] {
    background: #2b3c52;
  }

  .listbox:focus-visible li.active {
    outline: 1px solid var(--accent);
  }

  .label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .empty {
    color: var(--muted);
    cursor: default;
  }

  .empty:hover {
    background: transparent;
  }
</style>
