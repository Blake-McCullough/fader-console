<script lang="ts">
  // An app's icon, its song cover, or (with neither) a letter tile in its colour.
  import { coverUrl, iconUrl } from "../lib/api";
  import { fallbackColor, MASTER } from "../lib/model";
  import { live } from "../lib/state.svelte";

  interface Props {
    key: string | null | undefined;
    name: string;
    size: number;
    /** "RRGGBB" for the letter tile (default: the app's fallback colour). */
    color?: string;
    grey?: boolean;
    cover?: string | null;
    radius?: number;
    /** Whether the app has an icon (default: what the engine's snapshot says). */
    known?: boolean;
  }
  let { key, name, size, color, grey = false, cover = null, radius, known }: Props = $props();

  let failed = $state<string | null>(null);
  const r = $derived(radius ?? Math.round(size * 0.22));
  const hasIcon = $derived(
    !!key && key !== MASTER && (known ?? (live.snap?.icons ?? []).includes(key)),
  );
  const src = $derived(cover ? coverUrl(cover) : hasIcon && key ? iconUrl(key) : null);
  const tile = $derived(grey ? "4A4F59" : (color || fallbackColor(key || name || "?")));
  const letter = $derived((name.trim()[0] ?? "?").toUpperCase());
</script>

{#if key === MASTER}
  <span
    class="tile"
    style:width="{size}px"
    style:height="{size}px"
    style:border-radius="{r}px"
    style:background={grey ? "#4A4F59" : "var(--accent)"}
    aria-hidden="true"
  >
    <svg viewBox="0 0 64 64" width={size} height={size}>
      <polygon points="16,26 25,26 36,16 36,48 25,38 16,38" fill="white" />
      <path d="M41 25 a 10 10 0 0 1 0 14" stroke="white" stroke-width="3" fill="none" stroke-linecap="round" />
      <path d="M45 19 a 17 17 0 0 1 0 26" stroke="white" stroke-width="3" fill="none" stroke-linecap="round" />
    </svg>
  </span>
{:else if src && failed !== src}
  <img
    class="pic"
    class:grey
    {src}
    alt=""
    width={size}
    height={size}
    style:border-radius="{cover ? r : 0}px"
    onerror={() => (failed = src)}
  />
{:else}
  <span
    class="tile letter"
    style:width="{size}px"
    style:height="{size}px"
    style:border-radius="{r}px"
    style:background="#{tile}"
    style:font-size="{Math.max(8, Math.round(size * 0.5))}px"
    aria-hidden="true">{letter}</span
  >
{/if}

<style>
  .tile {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    overflow: hidden;
  }

  .letter {
    color: #fff;
    font-family: var(--display);
    font-weight: 700;
    line-height: 1;
  }

  .pic {
    display: block;
    flex: none;
    object-fit: contain;
  }

  .pic.grey {
    filter: grayscale(1) brightness(0.6);
  }
</style>
