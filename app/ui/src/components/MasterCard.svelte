<script lang="ts">
  // The knob's card: the console's main screen, the master volume, and two page settings.
  import { api } from "../lib/api";
  import { pct } from "../lib/model";
  import type { ScreenFrame, Snapshot } from "../lib/types";
  import HSlider from "./HSlider.svelte";
  import MuteButton from "./MuteButton.svelte";
  import Ring from "./Ring.svelte";
  import ScreenCanvas from "./ScreenCanvas.svelte";

  let { snap, frame }: { snap: Snapshot; frame?: ScreenFrame } = $props();
  const master = $derived(snap.master);
  const value = $derived(master ? pct(master.volume) : 0);
  const shownPage = $derived(snap.pages[Math.min(snap.page, snap.pages.length - 1)]);
</script>

<section class="card master" aria-label="Master volume (the knob)">
  <header>
    <span class="title">MASTER</span>
    <span class="chip knob">KNOB</span>
  </header>
  <div class="bezel">
    {#if frame}
      <ScreenCanvas {frame} width={120} height={160} label="The console's main screen" />
    {:else}
      <div class="screen" role="img" aria-label="The console's main screen (drawn)">
        <div class="bar">
          <span class="page">{shownPage?.name ?? ""}</span>
          <span>{snap.page + 1} / {Math.max(1, snap.pages.length)}</span>
        </div>
        <Ring size={88} stroke={8} value={master?.muted ? 0 : value} track="#1E2530" fill="var(--accent)">
          <span class="big" class:muted={master?.muted}>{master?.muted ? "MUTE" : `${value}%`}</span>
          <span class="under">Master</span>
        </Ring>
      </div>
    {/if}
  </div>
  <p class="help">Turn the knob for master volume · click to mute</p>
  <div class="row">
    <MuteButton
      muted={!!master?.muted}
      disabled={!master}
      label={master?.muted ? "Unmute the master volume" : "Mute the master volume"}
      onclick={() => api.toggleMute(["master"])}
    />
    <HSlider
      {value}
      muted={master?.muted}
      disabled={!master}
      label="Master volume"
      track={6}
      thumb={16}
      trackColor="#3A3F47"
      thumbColor="#3DA5FF"
      onchange={(v) => api.setMaster(v)}
    />
  </div>
  <div class="checks">
    <label>
      <input
        type="checkbox"
        checked={snap.config.live_screens}
        onchange={(e) => api.setConfig("live_screens", (e.currentTarget as HTMLInputElement).checked)}
      />
      <span>Show the console's own pixels (live, USB)</span>
    </label>
    <label>
      <input
        type="checkbox"
        checked={snap.config.extra_pages}
        onchange={(e) => api.setConfig("extra_pages", (e.currentTarget as HTMLInputElement).checked)}
      />
      <span>Put other apps on extra pages</span>
    </label>
  </div>
</section>

<style>
  .master {
    display: flex;
    flex-direction: column;
    align-items: center;
    background: var(--master-card);
    border-color: var(--master-border);
    min-width: 0;
  }

  header {
    align-self: stretch;
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 20px;
  }

  .title {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 1px;
    color: var(--muted);
  }

  .knob {
    background: var(--master-chip);
    color: var(--master-chip-text);
  }

  .bezel {
    margin-top: 12px;
    padding: 5px;
    background: #232830;
    border: 1px solid #313742;
    border-radius: 7px;
  }

  .screen {
    width: 120px;
    height: 160px;
    background: #000;
    display: flex;
    flex-direction: column;
    align-items: center;
    overflow: hidden;
  }

  .bar {
    align-self: stretch;
    height: 22px;
    padding: 0 8px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    background: #151a21;
    color: #fff;
    font-size: 10px;
    font-weight: 600;
  }

  .bar .page {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 70px;
  }

  .screen :global(.ring) {
    margin-top: 14px;
  }

  .big {
    font-family: var(--display);
    font-size: 23px;
    font-weight: 700;
    line-height: 26px;
    color: #fff;
  }

  .big.muted {
    color: #ff6b80;
    font-size: 19px;
  }

  .under {
    font-size: 9px;
    color: #9aa1ac;
    line-height: 12px;
  }

  .help {
    margin: 12px 0 0;
    max-width: 170px;
    text-align: center;
    color: var(--muted);
    font-size: 12px;
    line-height: 15px;
  }

  .row {
    margin-top: 14px;
    align-self: stretch;
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .checks {
    margin-top: auto;
    padding-top: 16px;
    align-self: stretch;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  label {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    font-size: 13px;
    line-height: 16px;
    color: var(--text);
    cursor: pointer;
  }

  label input {
    margin-top: 0;
  }
</style>
