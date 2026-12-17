<script lang="ts">
  // A horizontal volume slider (the master, and the flyout's rows). Arrows move it by 1,
  // Page Up / Page Down by 10; dragging sends ~25 updates a second.
  import { untrack } from "svelte";
  import { glide } from "../lib/glide";
  import { throttle } from "../lib/throttle";

  interface Props {
    value: number;
    label: string;
    muted?: boolean;
    disabled?: boolean;
    /** track and fill heights, thumb size and colours */
    track?: number;
    thumb?: number;
    fill?: string;
    mutedFill?: string;
    trackColor?: string;
    thumbColor?: string;
    onchange: (value: number) => void;
  }
  let {
    value,
    label,
    muted = false,
    disabled = false,
    track = 6,
    thumb = 16,
    fill = "var(--accent)",
    mutedFill = "#5A5F68",
    trackColor = "#3A3F47",
    thumbColor = "#FFFFFF",
    onchange,
  }: Props = $props();

  let local = $state(0);
  let holding = $state(false);
  let release: ReturnType<typeof setTimeout> | null = null;
  const send = throttle<number>((v) => onchange(v), 40);
  const shown = $derived(holding ? local : Math.max(0, Math.min(100, Math.round(value))));
  // drawn (the thumb too, so the input's own value): follows your hand at once, glides to
  // what the console and the PC change
  const pos = glide(untrack(() => value)); // starts where it is; the effect below moves it
  $effect(() => {
    if (holding) pos.set(local, { instant: true });
    else pos.target = Math.max(0, Math.min(100, value));
  });

  function set(v: number, now = false) {
    v = Math.max(0, Math.min(100, Math.round(v)));
    local = v;
    holding = true;
    if (release) clearTimeout(release);
    release = setTimeout(() => (holding = false), 1200);
    send.push(v);
    if (now) send.flush();
  }

  function keydown(e: KeyboardEvent) {
    const step: Record<string, number> = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1, PageUp: 10, PageDown: -10 };
    if (e.key in step) set(shown + step[e.key], true);
    else if (e.key === "Home") set(0, true);
    else if (e.key === "End") set(100, true);
    else return;
    e.preventDefault();
  }
</script>

<input
  class="hslider"
  type="range"
  min="0"
  max="100"
  step="any"
  value={pos.current}
  aria-label={label}
  aria-valuetext={muted ? `${shown}%, muted` : `${shown}%`}
  {disabled}
  style:--pos="{pos.current}"
  style:--track="{track}px"
  style:--thumb="{thumb}px"
  style:--fill={muted ? mutedFill : fill}
  style:--rest={trackColor}
  style:--knob={thumbColor}
  oninput={(e) => set(Number((e.currentTarget as HTMLInputElement).value))}
  onchange={(e) => set(Number((e.currentTarget as HTMLInputElement).value), true)}
  onkeydown={keydown}
/>

<style>
  .hslider {
    -webkit-appearance: none;
    appearance: none;
    display: block;
    width: 100%;
    min-width: 0;
    height: var(--thumb);
    margin: 0;
    padding: 0;
    background: transparent;
    cursor: pointer;
    --at: calc(var(--thumb) / 2 + (100% - var(--thumb)) * var(--pos) / 100);
  }

  .hslider:disabled {
    cursor: default;
    opacity: 0.5;
  }

  .hslider::-webkit-slider-runnable-track {
    height: var(--track);
    border-radius: calc(var(--track) / 2);
    background: linear-gradient(to right, var(--fill) 0 var(--at), var(--rest) var(--at) 100%);
  }

  .hslider::-webkit-slider-thumb {
    -webkit-appearance: none;
    appearance: none;
    width: var(--thumb);
    height: var(--thumb);
    margin-top: calc((var(--track) - var(--thumb)) / 2);
    border-radius: 50%;
    background: var(--knob);
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.4);
  }

  .hslider::-moz-range-track {
    height: var(--track);
    border-radius: calc(var(--track) / 2);
    background: linear-gradient(to right, var(--fill) 0 var(--at), var(--rest) var(--at) 100%);
  }

  .hslider::-moz-range-thumb {
    width: var(--thumb);
    height: var(--thumb);
    border: none;
    border-radius: 50%;
    background: var(--knob);
  }

  .hslider:focus-visible {
    outline: none;
  }

  .hslider:focus-visible::-webkit-slider-thumb {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
