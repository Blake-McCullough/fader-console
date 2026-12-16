<script lang="ts">
  // Updates: this version, checking for new ones, installing one.
  import { api } from "../lib/api";
  import type { Snapshot } from "../lib/types";

  let { snap, version }: { snap: Snapshot; version: string } = $props();
  let checked = $state(false);
  let checking = $state(false);
  let error = $state("");
  const u = $derived(snap.update);

  // like the Python app: any check that found the latest release (also the automatic ones)
  // says so; version is set once a check has seen a release
  const stateText = $derived.by(() => {
    if (error) return error;
    if (u.message) return u.message;
    if (u.busy || checking) return "Checking…";
    if (u.available && u.version) return `Version ${u.version} is out.`;
    if (checked || u.version) return "You have the latest version.";
    return "";
  });

  // answered once the check is done
  async function check() {
    checked = true;
    checking = true;
    error = "";
    try {
      await api.checkUpdates();
    } catch (e) {
      error = String(e);
    } finally {
      checking = false;
    }
  }

  async function install() {
    error = "";
    try {
      await api.installUpdate();
    } catch (e) {
      error = String(e);
    }
  }
</script>

<div class="page">
  <h1 class="page-title">Updates</h1>
  <section class="card">
    <p class="version">Fader Console {version}</p>
    <p class="hint">
      New versions come from github.com/Blake-McCullough/fader-console. The console updates its own firmware over Wi-Fi.
    </p>
    <label class="opt">
      <input
        type="checkbox"
        checked={snap.config.check_updates}
        onchange={(e) => api.setConfig("check_updates", (e.currentTarget as HTMLInputElement).checked)}
      />
      Check for updates automatically
    </label>
    <div class="buttons">
      <button type="button" class="raised" disabled={u.busy || checking} onclick={check}>Check now</button>
      {#if u.available && u.version}
        <button type="button" class="raised primary" disabled={u.busy} onclick={install}>
          {u.can_install ? `Update to ${u.version}` : "Open the release page"}
        </button>
      {/if}
    </div>
    <p class="state" role="status">{stateText}</p>
  </section>
</div>

<style>
  .page {
    padding: 22px 29px 32px;
    display: flex;
    flex-direction: column;
    gap: 16px;
    max-width: 820px;
  }

  .card {
    padding: 20px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .version {
    margin: 0;
    font-family: var(--display);
    font-size: 18px;
    font-weight: 600;
  }

  .opt {
    display: flex;
    align-items: center;
    gap: 9px;
    font-size: 14px;
    cursor: pointer;
  }

  .buttons {
    display: flex;
    gap: 8px;
  }

  .state {
    margin: 0;
    min-height: 20px;
    font-size: 14px;
  }
</style>
