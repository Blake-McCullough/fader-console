<script lang="ts">
  // Collections and Joined apps: the same page for both kinds of group.
  import { open as pickFolder } from "@tauri-apps/plugin-dialog";
  import ColorField from "../components/ColorField.svelte";
  import ListBox from "../components/ListBox.svelte";
  import MenuButton from "../components/MenuButton.svelte";
  import { appEntries, newGroup } from "../lib/actions";
  import { api } from "../lib/api";
  import { ask, confirm } from "../lib/dialogs.svelte";
  import { appName, runningNow, usedOn } from "../lib/model";
  import { nav } from "../lib/nav.svelte";
  import type { Group, Snapshot } from "../lib/types";
  import { GAME_FOLDERS } from "../lib/folders";

  let { snap, kind }: { snap: Snapshot; kind: "collection" | "joined" } = $props();

  const coll = $derived(kind === "collection");
  const groups = $derived<Group[]>(coll ? snap.config.collections : snap.config.joined);
  const cur = $derived(groups.find((g) => g.id === nav.group[kind]) ?? groups[0] ?? null);
  const cfg = $derived(snap.config);

  let appSel = $state<string[]>([]);
  let folderSel = $state<number | null>(null);
  let nameDraft = $state("");
  let nameFocused = $state(false);

  $effect(() => {
    if (!nameFocused) nameDraft = cur?.name ?? "";
  });

  function select(ids: string[]) {
    nav.group[kind] = ids[0] ?? null;
    appSel = [];
    folderSel = null;
  }

  function update(changes: Record<string, unknown>) {
    if (cur) api.updateGroup(kind, cur.id, changes);
  }

  async function create() {
    const id = await newGroup(kind, snap);
    if (id) nav.group[kind] = id;
  }

  async function remove() {
    if (!cur) return;
    if (await confirm("Delete", `Delete “${cur.name}”? Faders set to it will be emptied.`)) {
      await api.deleteGroup(kind, cur.id);
      nav.group[kind] = null;
    }
  }

  function rename() {
    const name = nameDraft.trim();
    if (cur && name && name !== cur.name) update({ name });
  }

  async function addFolder() {
    if (!cur) return;
    try {
      const path = await pickFolder({ directory: true, title: "Folder with games in it" });
      if (typeof path === "string" && path) update({ folders: [...(cur.folders ?? []), path] });
    } catch (e) {
      console.error("folder picker failed", e);
    }
  }

  async function addText() {
    if (!cur) return;
    const text = await ask("Add folder name", "Any program whose path contains this counts, e.g. steamapps");
    if (text && text.trim()) update({ folders: [...(cur.folders ?? []), text.trim()] });
  }

  function removeFolder() {
    if (!cur || folderSel === null) return;
    const folders = [...(cur.folders ?? [])];
    folders.splice(folderSel, 1);
    folderSel = null;
    update({ folders });
  }

  function gameFolders() {
    if (!cur) return;
    const have = new Set((cur.folders ?? []).map((f) => f.toLowerCase()));
    update({ folders: [...(cur.folders ?? []), ...GAME_FOLDERS.filter((f) => !have.has(f.toLowerCase()))] });
  }

  function editFolder(i: number, text: string) {
    if (!cur) return;
    const folders = [...(cur.folders ?? [])];
    folders[i] = text.trim();
    update({ folders: folders.filter(Boolean) });
  }
</script>

<div class="page">
  <h1 class="page-title">{coll ? "Collections" : "Joined apps"}</h1>
  <p class="hint">
    {#if coll}
      A fader set to a collection controls whichever of its apps is running, e.g. the game you're playing. If several
      are running, the one started last wins. Games in the usual game folders (Steam, Epic, Riot…) are found by
      themselves.
    {:else}
      Apps joined together move as one: the fader sets all of them to the same volume, and muting mutes them all. Handy
      for e.g. Discord and your game's voice chat, or two music players.
    {/if}
  </p>

  <div class="body">
    <div class="left">
      <ListBox
        items={groups.map((g) => ({ id: g.id, label: g.name }))}
        selected={cur ? [cur.id] : []}
        label={coll ? "Collections" : "Joined groups"}
        onselect={select}
      />
      <div class="buttons">
        <button type="button" class="raised" onclick={create}>New</button>
        <button type="button" class="raised" disabled={!cur} onclick={remove}>Delete</button>
      </div>
    </div>

    <section class="card editor" aria-label={cur ? cur.name : "No group"}>
      {#if cur}
        <div class="grid">
          <label for="group-name">Name</label>
          <input
            id="group-name"
            class="field name"
            placeholder="Shown on the console"
            bind:value={nameDraft}
            onfocus={() => (nameFocused = true)}
            onblur={() => {
              nameFocused = false;
              rename();
            }}
            onkeydown={(e) => e.key === "Enter" && rename()}
          />
          <span class="label">Colour</span>
          <ColorField value={cur.color} label="Colour of “{cur.name}”" onchange={(c) => update({ color: c })} />
        </div>

        <h2>Apps</h2>
        <ListBox
          items={cur.apps.map((k) => ({ id: k, label: `${appName(cfg, k)}   (${k})`, iconKey: k }))}
          selected={appSel}
          multi
          label="Apps in “{cur.name}”"
          empty="No apps yet: add some with Add app."
          onselect={(ids) => (appSel = ids)}
        />
        <div class="buttons">
          <MenuButton
            label="Add app"
            entries={() =>
              appEntries(
                snap,
                (k) => {
                  if (cur && !cur.apps.includes(k)) update({ apps: [...cur.apps, k] });
                },
                cur?.apps ?? [],
              )}>Add app</MenuButton
          >
          <button
            type="button"
            class="raised"
            disabled={!appSel.length}
            onclick={() => {
              if (cur) update({ apps: cur.apps.filter((a) => !appSel.includes(a)) });
              appSel = [];
            }}>Remove</button
          >
        </div>

        {#if coll}
          <h2 id="folders-title">Also count any program in these folders</h2>
          <ul class="folders" aria-labelledby="folders-title">
            {#each cur.folders ?? [] as folder, i (i + folder)}
              <li class:selected={folderSel === i}>
                <input
                  class="field"
                  value={folder}
                  aria-label="Folder {i + 1}"
                  onfocus={() => (folderSel = i)}
                  onchange={(e) => editFolder(i, (e.currentTarget as HTMLInputElement).value)}
                />
              </li>
            {:else}
              <li class="none">No folders.</li>
            {/each}
          </ul>
          <div class="buttons">
            <button type="button" class="raised" onclick={addFolder}>Add folder…</button>
            <button type="button" class="raised" onclick={addText}>Add text…</button>
            <button type="button" class="raised" disabled={folderSel === null} onmousedown={(e) => e.preventDefault()} onclick={removeFolder}>Remove</button>
            <button type="button" class="raised" onclick={gameFolders}>Add the usual game folders</button>
          </div>
        {/if}

        <div class="foot">
          <p class="small" aria-live="polite">{runningNow(snap, kind, cur)}</p>
          <p class="small">{usedOn(cfg, kind, cur.id)}</p>
        </div>
      {:else}
        <p class="small">Make one with New.</p>
      {/if}
    </section>
  </div>
</div>

<style>
  .page {
    padding: 22px 29px 24px;
    display: flex;
    flex-direction: column;
    min-height: 100%;
    box-sizing: border-box;
  }

  .hint {
    margin-top: 6px;
    max-width: 820px;
  }

  .body {
    margin-top: 20px;
    display: flex;
    gap: 16px;
    align-items: flex-start;
  }

  .left {
    width: 220px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .left :global(.listbox) {
    height: 360px;
    background: var(--card);
    border-color: var(--card-border);
    border-radius: 18px;
    padding: 8px;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .editor {
    flex: 1;
    min-width: 0;
    padding: 20px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .grid {
    display: grid;
    grid-template-columns: 80px 1fr;
    align-items: center;
    gap: 12px 14px;
  }

  .grid label,
  .grid .label {
    font-size: 14px;
    color: var(--text);
  }

  .name {
    max-width: 380px;
    width: 100%;
  }

  h2 {
    margin: 8px 0 0;
    font-size: 14px;
    font-weight: 600;
  }

  .editor :global(.listbox) {
    min-height: 120px;
    max-height: 220px;
  }

  .folders {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 220px;
    overflow-y: auto;
  }

  .folders .field {
    width: 100%;
    height: 32px;
  }

  .folders li.selected .field {
    border-color: var(--accent);
  }

  .none {
    color: var(--muted);
    font-size: 13px;
  }

  .foot {
    margin-top: 6px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .foot p {
    margin: 0;
  }
</style>
