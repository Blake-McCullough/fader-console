<script lang="ts">
  // A 270° dial: open at the bottom, filled clockwise from the bottom left.
  import { untrack, type Snippet } from "svelte";
  import { clamp, glide } from "../lib/glide";

  interface Props {
    size: number;
    stroke: number;
    value: number;
    track: string;
    fill: string;
    children?: Snippet;
  }
  let { size, stroke, value, track, fill, children }: Props = $props();
  const r = $derived((size - stroke) / 2);
  const c = $derived(2 * Math.PI * r);
  const arc = $derived(c * 0.75);
  const level = glide(untrack(() => value)); // starts where it is; the effect below moves it
  $effect(() => {
    level.target = clamp(value);
  });
  const v = $derived(level.current);
</script>

<div class="ring" style:width="{size}px" style:height="{size}px">
  <svg width={size} height={size} viewBox="0 0 {size} {size}" aria-hidden="true">
    <g transform="rotate(135 {size / 2} {size / 2})">
      <circle
        cx={size / 2}
        cy={size / 2}
        {r}
        fill="none"
        stroke={track}
        stroke-width={stroke}
        stroke-linecap="round"
        stroke-dasharray="{arc} {c}"
      />
      {#if v > 0}
        <circle
          cx={size / 2}
          cy={size / 2}
          {r}
          fill="none"
          stroke={fill}
          stroke-width={stroke}
          stroke-linecap="round"
          stroke-dasharray="{(arc * v) / 100} {c}"
        />
      {/if}
    </g>
  </svg>
  <div class="inside">{@render children?.()}</div>
</div>

<style>
  .ring {
    position: relative;
    flex: none;
  }

  svg {
    position: absolute;
    inset: 0;
  }

  .inside {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
  }
</style>
