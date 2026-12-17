<script lang="ts">
  // A channel strip's fader: a groove filled from the bottom in the fader's colour and a light
  // thumb. A real range input sits on top (rotated), so mouse, touch and keyboard all work:
  // arrows move it by 1, Page Up / Page Down by 10. Dragging sends ~25 updates a second.
  import { untrack } from "svelte";
  import { glide } from "../lib/glide";
  import { throttle } from "../lib/throttle";

  interface Props {
    value: number;
    /** "RRGGBB" */
    color: string;
    muted?: boolean;
    disabled?: boolean;
    label: string;
    onchange: (value: number) => void;
  }
  let { value, color, muted = false, disabled = false, label, onchange }: Props = $props();

  const HOLD_MS = 1200;
  let local = $state(0);
  let holding = $state(false);
  let release: ReturnType<typeof setTimeout> | null = null;
  const send = throttle<number>((v) => onchange(v), 40);

  // while you move it, the engine's (older) value doesn't make it jump back
  const shown = $derived(holding ? local : Math.max(0, Math.min(100, Math.round(value))));
  // drawn: follows your hand at once, glides to what the console and the PC change
  const pos = glide(untrack(() => value)); // starts where it is; the effect below moves it
  $effect(() => {
    if (holding) pos.set(local, { instant: true });
    else pos.target = Math.max(0, Math.min(100, value));
  });

  function hold() {
    holding = true;
    if (release) clearTimeout(release);
    release = setTimeout(() => (holding = false), HOLD_MS);
  }

  function set(v: number, now = false) {
    v = Math.max(0, Math.min(100, Math.round(v)));
    local = v;
    hold();
    send.push(v);
    if (now) send.flush();
  }

  function keydown(e: KeyboardEvent) {
    const step: Record<string, number> = {
      ArrowUp: 1,
      ArrowRight: 1,
      ArrowDown: -1,
      ArrowLeft: -1,
      PageUp: 10,
      PageDown: -10,
    };
    if (e.key in step) set(shown + step[e.key], true);
    else if (e.key === "Home") set(0, true);
    else if (e.key === "End") set(100, true);
    else return;
    e.preventDefault();
  }
</script>

<div class="fader" class:disabled style:--fill={muted ? "#4A505B" : `#${color}`} style:--line="#{color}">
  <div class="groove"><div class="filled" style:height="{disabled ? 0 : pos.current}%"></div></div>
  {#if !disabled}
    <div class="thumb" style:bottom="{pos.current}%"><span class="line"></span></div>
  {/if}
  <input
    type="range"
    min="0"
    max="100"
    step="1"
    value={shown}
    aria-label={label}
    aria-orientation="vertical"
    aria-valuetext={muted ? `${shown}%, muted` : `${shown}%`}
    {disabled}
    oninput={(e) => set(Number((e.currentTarget as HTMLInputElement).value))}
    onchange={(e) => set(Number((e.currentTarget as HTMLInputElement).value), true)}
    onkeydown={keydown}
  />
</div>

<style>
  .fader {
    position: relative;
    width: 60px;
    height: 196px;
    flex: none;
  }

  .groove {
    position: absolute;
    left: 27px;
    top: 0;
    bottom: 0;
    width: 6px;
    border-radius: 3px;
    background: var(--track);
    overflow: hidden;
  }

  .filled {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    background: var(--fill);
    border-radius: 3px;
  }

  .thumb {
    position: absolute;
    left: 10px;
    width: 40px;
    height: 22px;
    margin-bottom: -11px;
    box-sizing: border-box;
    border-radius: 6px;
    background: #e8eaed;
    box-shadow:
      0 2px 6px rgba(0, 0, 0, 0.45),
      0 0 0 1px rgba(0, 0, 0, 0.25);
    display: flex;
    align-items: center;
    justify-content: center;
    pointer-events: none;
  }

  .line {
    width: 26px;
    height: 3px;
    border-radius: 2px;
    background: var(--line);
  }

  input {
    position: absolute;
    /* 196 x 60, turned upright over the 60 x 196 box */
    width: 196px;
    height: 60px;
    left: -68px;
    top: 68px;
    margin: 0;
    transform: rotate(-90deg);
    opacity: 0;
    cursor: pointer;
    -webkit-appearance: none;
    appearance: none;
    background: transparent;
  }

  input::-webkit-slider-thumb {
    -webkit-appearance: none;
    width: 1px;
    height: 60px;
  }

  input:disabled {
    cursor: default;
  }

  .fader:has(input:focus-visible) .thumb {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .fader:has(input:focus-visible).disabled .groove {
    outline: 2px solid var(--accent);
  }
</style>
