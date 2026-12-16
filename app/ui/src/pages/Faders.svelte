<script lang="ts">
  // The Faders page: one channel strip per fader of the page being edited, and the knob.
  import ChannelStrip from "../components/ChannelStrip.svelte";
  import ConnectionChip from "../components/ConnectionChip.svelte";
  import MasterCard from "../components/MasterCard.svelte";
  import PagePills from "../components/PagePills.svelte";
  import { api } from "../lib/api";
  import { connectionChip, editablePage, knobHint, NUM_FADERS, whereLine } from "../lib/model";
  import type { ScreenFrame, Snapshot } from "../lib/types";

  let { snap, screens }: { snap: Snapshot; screens: Record<string, ScreenFrame> } = $props();

  let picked = $state(0);
  const pages = $derived(snap.config.pages);
  const edit = $derived(Math.min(picked, Math.max(0, pages.length - 1)));
  const shown = $derived(editablePage(snap, edit));
  const onConsole = $derived(snap.attached && snap.page === edit);
  // the live pictures show the console's page: only use them when that's the one edited
  const live = $derived(onConsole ? screens : {});
</script>

<div class="page">
  <header class="head">
    <h1 class="page-title">Faders</h1>
    <PagePills {pages} current={edit} onpick={(i) => (picked = i)} />
    <p class="hint">{knobHint(snap.config)}</p>
    <div class="right">
      <ConnectionChip chip={connectionChip(snap)} />
      <button type="button" class="raised show" onclick={() => api.goToPage(edit)}>
        Show this page on the console
      </button>
    </div>
  </header>
  <p class="where">{whereLine(snap)}</p>
  <div class="grid">
    {#each { length: NUM_FADERS } as _, i (i)}
      <ChannelStrip
        {snap}
        page={edit}
        index={i}
        slot={pages[edit]?.faders[i] ?? { type: "empty" }}
        fader={shown?.faders[i]?.fader ?? null}
        {onConsole}
        frame={live[String(i + 1)]}
      />
    {/each}
    <MasterCard {snap} frame={snap.attached ? screens["0"] : undefined} />
  </div>
</div>

<style>
  .page {
    padding: 22px 29px 24px 29px;
    min-width: 0;
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 18px;
  }

  .hint {
    margin: 0;
    color: var(--muted);
    font-size: 13px;
  }

  .right {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .show {
    height: 38px;
    background: var(--card);
    border-color: var(--raised-border);
    font-weight: 500;
    padding: 0 16px;
  }

  .where {
    margin: 8px 0 12px;
    color: var(--muted);
    font-size: 12px;
    line-height: 16px;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(176px, 1fr));
    gap: 16px;
  }
</style>
