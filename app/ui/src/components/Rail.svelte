<script lang="ts">
  // The slim icon rail on the left of the main window.
  import { Layers, LayoutGrid, Link, RefreshCw, SlidersVertical } from "@lucide/svelte";
  import { nav, type PageId } from "../lib/nav.svelte";
  import ConsoleGlyph from "./ConsoleGlyph.svelte";

  let { updateAvailable = false }: { updateAvailable?: boolean } = $props();

  const items: { id: PageId; label: string; title: string }[] = [
    { id: "faders", label: "Faders", title: "Faders" },
    { id: "collections", label: "Collections", title: "Collections" },
    { id: "joined", label: "Joined", title: "Joined apps" },
    { id: "apps", label: "Apps", title: "Apps" },
    { id: "console", label: "Console", title: "Console" },
    { id: "updates", label: "Updates", title: "Updates" },
  ];
</script>

<nav class="rail" aria-label="Pages">
  <div class="mark" aria-hidden="true">
    <SlidersVertical size={20} strokeWidth={2.4} color="#06203f" />
  </div>
  <ul>
    {#each items as it (it.id)}
      <li>
        <button
          type="button"
          class="item"
          class:current={nav.page === it.id}
          aria-current={nav.page === it.id ? "page" : undefined}
          aria-label={it.id === "updates" && updateAvailable ? "Updates (an update is available)" : it.title}
          onclick={() => (nav.page = it.id)}
        >
          <span class="icon">
            {#if it.id === "faders"}
              <SlidersVertical size={20} aria-hidden="true" />
            {:else if it.id === "collections"}
              <Layers size={20} aria-hidden="true" />
            {:else if it.id === "joined"}
              <Link size={20} aria-hidden="true" />
            {:else if it.id === "apps"}
              <LayoutGrid size={20} aria-hidden="true" />
            {:else if it.id === "console"}
              <ConsoleGlyph />
            {:else}
              <RefreshCw size={20} aria-hidden="true" />
            {/if}
            {#if it.id === "updates" && updateAvailable}
              <span class="dot" aria-hidden="true"></span>
            {/if}
          </span>
          <span class="label">{it.label}</span>
        </button>
      </li>
    {/each}
  </ul>
</nav>

<style>
  .rail {
    width: 84px;
    flex: none;
    box-sizing: border-box;
    background: var(--rail);
    border-right: 1px solid var(--rail-border);
    display: flex;
    flex-direction: column;
    align-items: center;
    padding-top: 18px;
  }

  .mark {
    width: 38px;
    height: 38px;
    border-radius: 9px;
    background: var(--accent);
    display: flex;
    align-items: center;
    justify-content: center;
    margin-bottom: 18px;
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .item {
    width: 68px;
    height: 60px;
    padding: 10px 0 0;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
    border: none;
    border-radius: 12px;
    background: transparent;
    color: var(--muted-2);
  }

  .item:hover {
    color: var(--text);
  }

  .item.current {
    background: var(--rail-current);
    color: var(--accent);
  }

  .icon {
    position: relative;
    height: 20px;
    display: flex;
  }

  .label {
    font-size: 11px;
    font-weight: 500;
    line-height: 14px;
  }

  .dot {
    position: absolute;
    top: -2px;
    right: -4px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 0 2px var(--rail);
  }
</style>
