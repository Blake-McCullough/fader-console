<script lang="ts">
  // A button that opens a menu under it; the entries are made when it opens.
  import type { Snippet } from "svelte";
  import type { Anchor, MenuEntry } from "../lib/menu";
  import Menu from "./Menu.svelte";

  interface Props {
    entries: () => MenuEntry[];
    label: string;
    class?: string;
    disabled?: boolean;
    children: Snippet;
  }
  let { entries, label, class: cls = "raised", disabled = false, children }: Props = $props();
  let open = $state<{ anchor: Anchor; items: MenuEntry[] } | null>(null);
  let button: HTMLButtonElement | undefined = $state();

  function toggle() {
    if (open) {
      open = null;
      return;
    }
    const r = button!.getBoundingClientRect();
    open = { anchor: { left: r.left, top: r.bottom + 4, bottom: r.top - 4 }, items: entries() };
  }
</script>

<button
  bind:this={button}
  type="button"
  class={cls}
  aria-haspopup="menu"
  aria-expanded={!!open}
  {disabled}
  onclick={toggle}
  onkeydown={(e) => {
    if (e.key === "ArrowDown" && !open) {
      e.preventDefault();
      toggle();
    }
  }}>{@render children()}</button
>
{#if open}
  <Menu
    items={open.items}
    anchor={open.anchor}
    {label}
    onclose={() => {
      open = null;
      button?.focus();
    }}
  />
{/if}
