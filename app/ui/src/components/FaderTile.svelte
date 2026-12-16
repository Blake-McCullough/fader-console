<script lang="ts">
  // What a fader's own little screen shows: the live picture when previews are on, or a
  // drawing of it (icon or song cover, the level, the name).
  import { pct } from "../lib/model";
  import type { FaderState, ScreenFrame } from "../lib/types";
  import AppIcon from "./AppIcon.svelte";
  import ScreenCanvas from "./ScreenCanvas.svelte";

  interface Props {
    n: number;
    fader: FaderState | null;
    frame?: ScreenFrame;
  }
  let { n, fader, frame }: Props = $props();
</script>

<div class="bezel">
  {#if frame}
    <ScreenCanvas {frame} width={72} height={144} label="Fader {n} screen on the console" />
  {:else}
    <div class="screen" role="img" aria-label="Fader {n} screen (drawn)">
      {#if fader}
        <AppIcon
          key={fader.icon_key}
          name={fader.name}
          size={52}
          color={fader.color}
          cover={fader.cover}
          grey={fader.idle || fader.muted}
          radius={10}
        />
        {#if fader.idle}
          <span class="num idle">--</span>
        {:else if fader.muted}
          <span class="num muted">MUTE</span>
        {:else}
          <span class="num">{pct(fader.volume)}%</span>
        {/if}
        <span class="name">{fader.name}</span>
      {:else}
        <span class="dash" aria-hidden="true">–</span>
      {/if}
    </div>
  {/if}
</div>

<style>
  .bezel {
    padding: 4px;
    background: #232830;
    border: 1px solid #313742;
    border-radius: 6px;
    flex: none;
  }

  .screen {
    width: 72px;
    height: 144px;
    background: #000;
    display: flex;
    flex-direction: column;
    align-items: center;
    padding-top: 8px;
    box-sizing: border-box;
    overflow: hidden;
  }

  .num {
    margin-top: 17px;
    font-family: var(--display);
    font-size: 22px;
    font-weight: 700;
    line-height: 26px;
    color: #fff;
    letter-spacing: -0.3px;
  }

  .num.muted {
    color: #ff6b80;
  }

  .num.idle {
    color: #8a919c;
  }

  .name {
    margin-top: 1px;
    max-width: 66px;
    font-size: 10px;
    font-weight: 600;
    line-height: 13px;
    color: #fff;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .dash {
    margin-top: 40px;
    width: 52px;
    height: 52px;
    margin-top: 0;
    border-radius: 10px;
    background: #4a4f59;
    color: #fff;
    font-size: 26px;
    display: flex;
    align-items: center;
    justify-content: center;
  }
</style>
