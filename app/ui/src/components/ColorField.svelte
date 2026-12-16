<script lang="ts">
  // A colour: the swatch opens the colour picker; Clear goes back to the icon's colour.
  interface Props {
    value: string;
    label: string;
    /** shown on the swatch when no colour is chosen ("RRGGBB") */
    fallback?: string;
    compact?: boolean;
    onchange: (hex: string) => void;
  }
  let { value, label, fallback = "3DA5FF", compact = false, onchange }: Props = $props();
  const hex = $derived((value || "").replace(/^#/, "").toUpperCase());
</script>

<div class="color" class:compact>
  <input
    type="color"
    class="swatch"
    class:auto={!hex}
    aria-label={label}
    value="#{(hex || fallback).toLowerCase()}"
    onchange={(e) => onchange((e.currentTarget as HTMLInputElement).value.slice(1).toUpperCase())}
  />
  {#if !compact}
    <span class="text">{hex ? `#${hex}` : "Automatic (from the icon)"}</span>
  {/if}
  {#if hex}
    <button type="button" class="raised clear" aria-label="Clear {label}" onclick={() => onchange("")}>Clear</button>
  {/if}
</div>

<style>
  .color {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .swatch {
    width: 44px;
    height: 32px;
    padding: 3px;
    box-sizing: border-box;
    border: 1px solid var(--raised-border);
    border-radius: 8px;
    background: var(--raised);
    cursor: pointer;
    flex: none;
  }

  .swatch::-webkit-color-swatch-wrapper {
    padding: 0;
  }

  .swatch::-webkit-color-swatch {
    border: none;
    border-radius: 5px;
  }

  .swatch.auto {
    opacity: 0.45;
  }

  .compact .swatch {
    width: 36px;
    height: 28px;
  }

  .text {
    color: var(--muted);
    font-size: 13px;
  }

  .clear {
    height: 30px;
    padding: 0 10px;
    font-size: 13px;
  }
</style>
