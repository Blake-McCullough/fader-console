<script lang="ts">
  // The main window: the icon rail and the page it has open.
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import DialogHost from "./components/DialogHost.svelte";
  import Rail from "./components/Rail.svelte";
  import { api, appVersion } from "./lib/api";
  import { nav, type PageId } from "./lib/nav.svelte";
  import { follow, live } from "./lib/state.svelte";
  import Apps from "./pages/Apps.svelte";
  import Console from "./pages/Console.svelte";
  import Faders from "./pages/Faders.svelte";
  import Groups from "./pages/Groups.svelte";
  import Updates from "./pages/Updates.svelte";

  let version = $state("");
  const snap = $derived(live.snap);

  onMount(() => {
    let stop: (() => void) | undefined;
    let stopNav: (() => void) | undefined;
    follow().then((s) => (stop = s));
    // the tray's "Update to…" on a build that can't update itself opens the Updates page
    listen<PageId>("navigate", (e) => (nav.page = e.payload)).then(
      (s) => (stopNav = s),
      () => {},
    );
    appVersion().then(
      (v) => (version = v),
      () => (version = ""),
    );
    return () => {
      stop?.();
      Promise.resolve().then(stopNav).catch(() => {});
    };
  });

  // the console streams its screens only while the Faders page is on show (the engine also
  // checks that the window is shown, the setting is on and the link is USB)
  $effect(() => {
    const on = nav.page === "faders";
    api.setPreview(on).catch(() => {});
  });

  // the window is let go of a while after it's closed; made again, it opens on this page
  $effect(() => {
    api.windowPage(nav.page).catch(() => {});
  });

  // icons for every app the window may show (the engine looks each up once)
  let asked = "";
  $effect(() => {
    if (!snap) return;
    const keys = [...new Set([...Object.keys(snap.config.known_apps), ...snap.sessions.map((s) => s.key)])].sort();
    const id = keys.join("\n");
    if (id !== asked && keys.length) {
      asked = id;
      api.wantIcons(keys).catch(() => {});
    }
  });
</script>

<div class="window">
  <Rail updateAvailable={!!snap?.update.available} />
  <main class="content">
    {#if !snap}
      <p class="loading">Starting…</p>
    {:else if nav.page === "faders"}
      <Faders {snap} screens={live.screens} />
    {:else if nav.page === "collections"}
      {#key "collection"}<Groups {snap} kind="collection" />{/key}
    {:else if nav.page === "joined"}
      {#key "joined"}<Groups {snap} kind="joined" />{/key}
    {:else if nav.page === "apps"}
      <Apps {snap} />
    {:else if nav.page === "console"}
      <Console {snap} />
    {:else}
      <Updates {snap} {version} />
    {/if}
  </main>
</div>
<DialogHost />

<style>
  .window {
    display: flex;
    height: 100vh;
    min-width: 0;
  }

  .content {
    flex: 1;
    min-width: 0;
    overflow: auto;
  }

  .loading {
    padding: 30px;
    color: var(--muted);
  }
</style>
