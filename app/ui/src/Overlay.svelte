<script lang="ts">
  // The volume overlay (?view=overlay): what the console just changed, for a moment at the top
  // of the screen. The app shows and hides the window; this fades it in and out.
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import AppIcon from "./components/AppIcon.svelte";
  import { api } from "./lib/api";
  import { glide } from "./lib/glide";
  import type { Overlay } from "./lib/types";

  /** The app hides the window 1.6 s after the last change: fade out just before that. */
  const FADE_AFTER = 1250;

  let o = $state<Overlay | null>(null);
  let shown = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** The level drawn: glides while the same thing keeps changing. */
  const level = glide(0);

  function show(next: Overlay) {
    const same = shown && o !== null && o.icon_key === next.icon_key && o.name === next.name;
    if (same) level.target = next.volume;
    else level.set(next.volume, { instant: true });
    o = next;
    shown = true;
    clearTimeout(timer);
    timer = setTimeout(() => (shown = false), FADE_AFTER);
  }

  onMount(() => {
    const stop = listen<Overlay>("overlay", (e) => show(e.payload));
    // a window just made missed the change that made it
    api
      .lastOverlay()
      .then((last) => last && show(last))
      .catch(() => {});
    return () => {
      clearTimeout(timer);
      stop.then((f) => f()).catch(() => {});
    };
  });
</script>

{#if o}
  <div class="overlay" class:shown class:muted={o.muted} role="status" aria-live="polite">
    <AppIcon key={o.icon_key} name={o.name} size={44} color={o.color} known={o.has_icon} radius={10} />
    <div class="text">
      <div class="top">
        <span class="name">{o.name}</span>
        <span class="level">{o.muted ? "Muted" : `${Math.round(level.current)}%`}</span>
      </div>
      <div class="track" aria-hidden="true">
        <div
          class="fill"
          style:transform="translateX({level.current - 100}%)"
          style:background={o.muted ? "#5b616b" : `#${o.color}`}
        ></div>
      </div>
    </div>
  </div>
{/if}

<style>
  :global(html.overlay-view),
  :global(html.overlay-view body) {
    background: transparent;
    overflow: hidden;
  }

  .overlay {
    position: absolute;
    inset: 8px;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 0 18px 0 16px;
    background: rgba(30, 33, 39, 0.95);
    border: 1px solid #383d46;
    border-radius: 16px;
    color: #edeff2;
    user-select: none;
    cursor: default;
    opacity: 0;
    transform: translateY(-6px);
    transition:
      opacity 0.25s ease,
      transform 0.25s ease;
  }

  .overlay.shown {
    opacity: 1;
    transform: none;
    transition:
      opacity 0.12s ease,
      transform 0.12s ease;
  }

  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 9px;
  }

  .top {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
  }

  .name {
    font-size: 15px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .level {
    flex: none;
    font-family: var(--display);
    font-size: 20px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  .muted .level {
    font-family: var(--font);
    font-size: 13px;
    font-weight: 600;
    color: var(--mute-text);
  }

  .track {
    height: 6px;
    border-radius: 3px;
    background: #2f343c;
    overflow: hidden;
  }

  .fill {
    width: 100%;
    height: 100%;
    border-radius: 3px;
    will-change: transform;
  }
</style>
