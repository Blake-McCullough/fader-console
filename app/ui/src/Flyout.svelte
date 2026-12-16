<script lang="ts">
  // The tray flyout: quick control of the master and the faders on the console's page.
  import { ChevronLeft, ChevronRight, Maximize2 } from "@lucide/svelte";
  import { onMount } from "svelte";
  import AppIcon from "./components/AppIcon.svelte";
  import HSlider from "./components/HSlider.svelte";
  import MuteButton from "./components/MuteButton.svelte";
  import Ring from "./components/Ring.svelte";
  import ScreenCanvas from "./components/ScreenCanvas.svelte";
  import { api } from "./lib/api";
  import {
    alsoPlaying,
    flyoutStatus,
    levelText,
    NUM_FADERS,
    pct,
    slotDescription,
  } from "./lib/model";
  import { follow, live } from "./lib/state.svelte";

  const MAX_HEIGHT = 680;
  let body: HTMLDivElement | undefined = $state();
  let foot: HTMLElement | undefined = $state();

  const snap = $derived(live.snap);
  const page = $derived(snap ? snap.pages[Math.min(snap.page, snap.pages.length - 1)] : undefined);
  const status = $derived(snap ? flyoutStatus(snap) : null);
  const also = $derived(snap ? alsoPlaying(snap) : null);
  const master = $derived(snap?.master ?? null);

  onMount(() => {
    let stop: (() => void) | undefined;
    follow().then((s) => (stop = s));
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape") api.closeFlyout().catch(() => {});
    };
    window.addEventListener("keydown", esc);
    // the window is as tall as what's in it (up to 680 px)
    const fit = () => {
      if (!body || !foot || !live.snap) return;
      const h = Math.ceil(body.scrollHeight + foot.offsetHeight + 2);
      api.fitFlyout(Math.min(MAX_HEIGHT, h)).catch(() => {});
    };
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(fit);
    if (body) ro?.observe(body);
    return () => {
      stop?.();
      ro?.disconnect();
      window.removeEventListener("keydown", esc);
    };
  });

  function goTo(i: number) {
    api.goToPage(i);
  }
</script>

<div class="flyout">
  <div class="body" bind:this={body}>
    <header>
      <div>
        <h1>Fader Console</h1>
        {#if status}
          <p class="status {status.tone}" title={status.title || undefined}>
            <span class="dot" aria-hidden="true"></span>{status.text}
          </p>
        {/if}
      </div>
      <button
        type="button"
        class="icon-btn"
        aria-label="Open the full window"
        title="Open the full window"
        onclick={() => api.openWindow()}
      >
        <Maximize2 size={18} aria-hidden="true" />
      </button>
    </header>

    {#if snap}
      <section class="master" aria-label="Master volume (the console's knob)">
        <Ring
          size={52}
          stroke={5}
          value={master && !master.muted ? pct(master.volume) : 0}
          track="#2F3F50"
          fill="#4CB8F5"
        >
          <span class="ring-num">{master ? pct(master.volume) : "--"}</span>
        </Ring>
        <div class="master-mid">
          <div class="master-title"><strong>Master</strong> <span>the console's knob</span></div>
          <HSlider
            value={master ? pct(master.volume) : 0}
            muted={master?.muted}
            disabled={!master}
            label="Master volume"
            track={6}
            thumb={18}
            fill="#4CB8F5"
            trackColor="#3D4550"
            thumbColor="#4CB8F5"
            onchange={(v) => api.setMaster(v)}
          />
        </div>
        <MuteButton
          flyout
          size={36}
          height={36}
          muted={!!master?.muted}
          disabled={!master}
          label={master?.muted ? "Unmute the master volume" : "Mute the master volume"}
          onclick={() => api.toggleMute(["master"])}
        />
      </section>

      {#if snap.pages.length > 3}
        <div class="switcher arrows" role="group" aria-label="The console's page">
          <button
            type="button"
            class="arrow"
            aria-label="Previous page"
            disabled={snap.page <= 0}
            onclick={() => goTo(snap.page - 1)}><ChevronLeft size={18} aria-hidden="true" /></button
          >
          <span class="current" aria-live="polite">{page?.name} <span class="of">· {snap.page + 1} / {snap.pages.length}</span></span>
          <button
            type="button"
            class="arrow"
            aria-label="Next page"
            disabled={snap.page >= snap.pages.length - 1}
            onclick={() => goTo(snap.page + 1)}><ChevronRight size={18} aria-hidden="true" /></button
          >
        </div>
      {:else}
        <div class="switcher" role="tablist" aria-label="The console's page">
          {#each snap.pages as p, i (i)}
            <button
              type="button"
              role="tab"
              class="seg"
              class:on={i === snap.page}
              aria-selected={i === snap.page}
              onclick={() => goTo(i)}>{p.name}</button
            >
          {/each}
        </div>
      {/if}

      <ul class="rows" aria-label="Faders on the console's page">
        {#each { length: NUM_FADERS } as _, i (i)}
          {@const view = page?.faders[i]}
          {@const f = view?.fader ?? null}
          {@const active = !!f && !f.idle}
          <li class="row">
            <span class="icon">
              {#if f}
                <AppIcon key={f.icon_key} name={f.name} size={40} color={f.color} cover={f.cover} grey={f.idle} radius={9} />
              {:else}
                <span class="dash" aria-hidden="true">–</span>
              {/if}
              <span class="badge" aria-hidden="true">{i + 1}</span>
            </span>
            <div class="mid">
              <div class="line">
                <span class="name">{f ? f.name : "Nothing"}</span>
                {#if f}<span class="desc">{slotDescription(snap.config, view?.slot ?? null, f, true)}</span>{/if}
                <span class="level" class:muted={active && f?.muted} class:idle={!active}>{f ? levelText(f) : ""}</span>
              </div>
              <HSlider
                value={active && f ? pct(f.volume) : 0}
                muted={f?.muted}
                disabled={!active}
                label="Fader {i + 1}: {f ? f.name : 'Nothing'}"
                track={4}
                thumb={16}
                fill="#4CB8F5"
                trackColor="#3A3F47"
                onchange={(v) => api.setFromWindow(snap.page, i, v)}
              />
            </div>
            <MuteButton
              flyout
              size={36}
              height={36}
              muted={active && !!f?.muted}
              disabled={!active}
              label={f?.muted ? `Unmute ${f?.name}` : `Mute ${f?.name ?? "fader " + (i + 1)}`}
              onclick={() => f && api.toggleMute(f.keys)}
            />
          </li>
        {/each}
      </ul>

      {#if also && also.apps.length}
        <section class="also" aria-labelledby="also-title">
          <h2 id="also-title">{also.heading}</h2>
          <ul>
            {#each also.apps as a (a.key)}
              <li>
                <AppIcon key={a.key} name={a.name} size={26} radius={6} />
                <span class="also-name">{a.name}</span>
                <span class="also-vol">{a.muted ? "Muted" : `${pct(a.volume)}%`}</span>
              </li>
            {/each}
          </ul>
        </section>
      {/if}
    {/if}
  </div>

  <footer bind:this={foot}>
    <div class="minis" aria-label="The console's screens">
      <span class="mini main">
        {#if live.screens["0"]}
          <ScreenCanvas frame={live.screens["0"]} width={30} height={40} label="Main screen" />
        {:else}
          <svg width="30" height="40" viewBox="0 0 30 40" role="img" aria-label="Main screen (drawn)">
            <rect width="30" height="40" fill="#000" />
            <circle cx="15" cy="21" r="7.5" fill="none" stroke="#2F3F50" stroke-width="2.5" />
            <circle
              cx="15"
              cy="21"
              r="7.5"
              fill="none"
              stroke="#4CB8F5"
              stroke-width="2.5"
              stroke-dasharray="{(35.3 * (master ? pct(master.volume) : 0)) / 100} 47.1"
              transform="rotate(135 15 21)"
              stroke-linecap="round"
            />
          </svg>
        {/if}
      </span>
      {#each { length: NUM_FADERS } as _, i (i)}
        {@const f = page?.faders[i]?.fader}
        <span class="mini fader">
          {#if live.screens[String(i + 1)]}
            <ScreenCanvas frame={live.screens[String(i + 1)]} width={18} height={36} label="Fader {i + 1} screen" />
          {:else}
            <svg width="18" height="36" viewBox="0 0 18 36" role="img" aria-label="Fader {i + 1} screen (drawn)">
              <rect width="18" height="36" fill="#000" />
              {#if f}
                <rect x="4" y="5" width="10" height="10" rx="2" fill={f.idle ? "#4A4F59" : `#${f.color}`} />
                <rect x="4" y="19" width="10" height="2" fill="#fff" />
                <rect x="5" y="24" width="8" height="1.5" fill="#9aa1ac" />
              {/if}
            </svg>
          {/if}
        </span>
      {/each}
    </div>
    <button type="button" class="open" onclick={() => api.openWindow()}>Open Fader Console</button>
  </footer>
</div>

<style>
  :global(html.flyout-view),
  :global(html.flyout-view body) {
    background: transparent;
  }

  .flyout {
    width: 100%;
    min-height: 100vh;
    max-height: 680px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    background: #24272d;
    border: 1px solid #353941;
    border-radius: 14px;
    overflow: hidden;
    color: #edeff2;
    font-family: var(--font);
    user-select: none;
  }

  .body {
    padding: 16px 16px 6px;
    overflow-y: auto;
    flex: none;
  }

  header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
  }

  h1 {
    margin: 0;
    font-size: 15px;
    font-weight: 700;
    line-height: 20px;
  }

  .status {
    display: flex;
    align-items: center;
    gap: 7px;
    margin: 0;
    color: #a3a9b3;
    font-size: 12.5px;
    line-height: 18px;
  }

  .status .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--off-dot);
  }

  .status.ok .dot {
    background: var(--ok-dot);
  }

  .status.warn .dot {
    background: var(--warn-dot);
  }

  .status.home .dot {
    background: #4cb8f5;
  }

  .icon-btn {
    width: 36px;
    height: 36px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: 9px;
    background: #2e3239;
    color: #edeff2;
  }

  .icon-btn:hover {
    background: #383d45;
  }

  .master {
    margin: 10px -4px 0;
    padding: 0 12px 0 10px;
    height: 78px;
    display: flex;
    align-items: center;
    gap: 14px;
    background: #1c2a38;
    border-radius: 12px;
  }

  .ring-num {
    font-size: 15px;
    font-weight: 700;
  }

  .master-mid {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .master-title strong {
    font-size: 15px;
    font-weight: 700;
  }

  .master-title span {
    margin-left: 6px;
    color: #a3a9b3;
    font-size: 13px;
  }

  .master :global(.mute.flyout) {
    background: #2a3a4b;
  }

  .switcher {
    margin-top: 10px;
    display: flex;
    gap: 2px;
    padding: 3px;
    height: 36px;
    box-sizing: border-box;
    background: #1c1f24;
    border-radius: 10px;
  }

  .seg {
    flex: 1;
    min-width: 0;
    border: none;
    border-radius: 8px;
    background: transparent;
    color: #a3a9b3;
    font-size: 14px;
    font-weight: 500;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .seg.on {
    background: #3a3f47;
    color: #edeff2;
    font-weight: 600;
  }

  .arrows {
    align-items: center;
    justify-content: space-between;
  }

  .arrow {
    width: 30px;
    height: 30px;
    border: none;
    border-radius: 8px;
    background: transparent;
    color: #edeff2;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .arrow:disabled {
    color: #5a5f68;
  }

  .current {
    font-size: 14px;
    font-weight: 600;
  }

  .current .of {
    color: #a3a9b3;
    font-weight: 500;
  }

  .rows {
    list-style: none;
    margin: 14px 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 42px;
  }

  .icon {
    position: relative;
    width: 40px;
    height: 40px;
    flex: none;
  }

  .dash {
    width: 40px;
    height: 40px;
    border-radius: 9px;
    background: #4a4f59;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 20px;
    color: #fff;
  }

  .badge {
    position: absolute;
    right: -4px;
    bottom: -4px;
    width: 19px;
    height: 19px;
    box-sizing: border-box;
    border: 2px solid #24272d;
    border-radius: 6px;
    background: #3a3f47;
    color: #edeff2;
    font-size: 11px;
    font-weight: 600;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .mid {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .line {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
  }

  .name {
    font-size: 14px;
    font-weight: 600;
    white-space: nowrap;
  }

  .desc {
    flex: 1;
    min-width: 0;
    color: #a3a9b3;
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .level {
    margin-left: auto;
    font-size: 14px;
    font-weight: 600;
    white-space: nowrap;
  }

  .level.muted {
    color: #ff8a9c;
  }

  .level.idle {
    color: #a3a9b3;
    font-weight: 500;
    font-size: 12px;
  }

  .also {
    margin-top: 14px;
    border-top: 1px solid #353941;
    padding-top: 14px;
  }

  h2 {
    margin: 0 0 8px;
    color: #a3a9b3;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 1px;
  }

  .also ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .also li {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 26px;
  }

  .also-name {
    flex: 1;
    font-size: 14px;
  }

  .also-vol {
    color: #a3a9b3;
    font-size: 14px;
  }

  footer {
    margin-top: auto;
    flex: none;
    height: 71px;
    padding: 0 16px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    background: #1f2227;
    border-top: 1px solid #353941;
  }

  .minis {
    display: flex;
    align-items: flex-end;
    gap: 6px;
  }

  .mini {
    display: block;
    border: 2px solid #3c3e44;
    border-radius: 3px;
    overflow: hidden;
    line-height: 0;
  }

  .open {
    height: 36px;
    padding: 0 16px;
    border: none;
    border-radius: 10px;
    background: #4cb8f5;
    color: #0b1a26;
    font-size: 14px;
    font-weight: 600;
  }

  .open:hover {
    background: #66c3f7;
  }
</style>
