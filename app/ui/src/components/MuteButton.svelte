<script lang="ts">
  // Mute / unmute: a speaker, or a speaker with an X in the mute colours when muted.
  import { Volume1, VolumeX } from "@lucide/svelte";

  interface Props {
    muted: boolean;
    label: string;
    disabled?: boolean;
    size?: number;
    height?: number;
    flyout?: boolean;
    onclick: () => void;
  }
  let { muted, label, disabled = false, size = 40, height = 36, flyout = false, onclick }: Props = $props();
</script>

<button
  type="button"
  class="mute"
  class:muted
  class:flyout
  style:width="{size}px"
  style:height="{height}px"
  aria-label={label}
  aria-pressed={muted}
  {disabled}
  {onclick}
>
  {#if muted}
    <VolumeX size={16} strokeWidth={2} aria-hidden="true" />
  {:else}
    <Volume1 size={16} strokeWidth={2} aria-hidden="true" />
  {/if}
</button>

<style>
  .mute {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    padding: 0;
    background: var(--raised);
    border: 1px solid var(--raised-border);
    border-radius: 10px;
    color: var(--text);
  }

  .mute:hover:not(:disabled) {
    background: var(--raised-hover);
  }

  .mute:disabled {
    color: #5c636e;
  }

  .mute.muted {
    background: var(--mute);
    border-color: var(--mute-border);
    color: var(--mute-text);
  }

  .mute.flyout {
    background: #2e3239;
    border: none;
    border-radius: 9px;
    color: #edeff2;
  }

  .mute.flyout:hover:not(:disabled) {
    background: #383d45;
  }

  .mute.flyout.muted {
    background: #4a2229;
    color: #ff8a9c;
  }
</style>
