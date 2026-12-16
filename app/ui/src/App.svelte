<script lang="ts">
  import { onMount } from "svelte";
  import { appVersion } from "./lib/api";

  let version = $state("");

  onMount(() => {
    appVersion().then(
      (v) => (version = v),
      () => (version = ""),
    );
  });
</script>

<main>
  <h1>Fader Console</h1>
  {#if version}
    <p class="version">Version {version}</p>
  {/if}
</main>

<style>
  main {
    padding: 32px;
  }

  h1 {
    margin: 0 0 8px;
    font-size: 22px;
    font-weight: 600;
  }

  .version {
    margin: 0;
    opacity: 0.6;
  }
</style>
