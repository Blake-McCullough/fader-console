<script lang="ts">
  // Every app seen: names and colours on the console, and which stay off "any other app".
  import AppIcon from "../components/AppIcon.svelte";
  import ColorField from "../components/ColorField.svelte";
  import { askProgram } from "../lib/actions";
  import { api } from "../lib/api";
  import { appName, fallbackColor, pct } from "../lib/model";
  import type { Snapshot } from "../lib/types";

  let { snap }: { snap: Snapshot } = $props();

  type Col = "app" | "program" | "now" | "name" | "hidden";
  let sortBy = $state<Col>("app");
  let asc = $state(true);
  let selected = $state<string[]>([]);
  let anchor = $state<string | null>(null);

  const cfg = $derived(snap.config);
  const hidden = $derived(new Set(cfg.hidden.map((h) => h.toLowerCase())));
  const running = $derived(new Map(snap.sessions.map((s) => [s.key, s])));

  function own(key: string) {
    return cfg.known_apps[key]?.name || key;
  }

  function nowText(key: string) {
    const s = running.get(key);
    return s ? (s.muted ? "muted" : `${pct(s.volume)}%`) : "";
  }

  const rows = $derived.by(() => {
    const keys = Object.keys(cfg.known_apps);
    const val = (k: string): string | number => {
      switch (sortBy) {
        case "program":
          return k;
        case "now": {
          const s = running.get(k);
          return s ? (s.muted ? -1 : s.volume) : -2;
        }
        case "name":
          return (cfg.names[k] ?? "").toLowerCase();
        case "hidden":
          return hidden.has(k) ? 1 : 0;
        default:
          return appName(cfg, k).toLowerCase();
      }
    };
    return keys.sort((a, b) => {
      const x = val(a);
      const y = val(b);
      const c = x < y ? -1 : x > y ? 1 : appName(cfg, a).toLowerCase() < appName(cfg, b).toLowerCase() ? -1 : 1;
      return asc ? c : -c;
    });
  });

  function sort(col: Col) {
    if (sortBy === col) asc = !asc;
    else {
      sortBy = col;
      asc = true;
    }
  }

  function pick(key: string, e: MouseEvent | KeyboardEvent) {
    if (e.ctrlKey || e.metaKey) {
      selected = selected.includes(key) ? selected.filter((k) => k !== key) : [...selected, key];
      anchor = key;
    } else if (e.shiftKey && anchor) {
      const a = rows.indexOf(anchor);
      const b = rows.indexOf(key);
      selected = rows.slice(Math.min(a, b), Math.max(a, b) + 1);
    } else {
      selected = [key];
      anchor = key;
    }
  }

  function rowKey(e: KeyboardEvent, key: string, i: number) {
    if (e.target !== e.currentTarget) return;
    if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      pick(key, { ctrlKey: true } as KeyboardEvent);
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const next = (e.currentTarget as HTMLElement).parentElement?.children[i + (e.key === "ArrowDown" ? 1 : -1)];
      (next as HTMLElement | undefined)?.focus();
    }
  }

  async function add() {
    const key = await askProgram(snap.platform);
    if (key) await api.addProgram(key);
  }

  async function forget() {
    if (!selected.length) return;
    await api.forgetApps(selected);
    selected = [];
  }

  const cols: { id: Col; label: string }[] = [
    { id: "app", label: "App" },
    { id: "program", label: "Program" },
    { id: "now", label: "Now" },
    { id: "name", label: "Name on the console" },
  ];
</script>

<div class="page">
  <h1 class="page-title">Apps</h1>
  <p class="hint">
    Every app that has played sound while Fader Console was running. Give apps a shorter name or their own colour, or
    keep ones you never want on a fader (like system sounds) off the “any other app” faders.
  </p>

  <div class="card table-card">
    <table role="grid" aria-label="Apps" aria-multiselectable="true">
      <thead>
        <tr>
          {#each cols as c (c.id)}
            <th aria-sort={sortBy === c.id ? (asc ? "ascending" : "descending") : "none"} class={c.id}>
              <button type="button" class="sort" onclick={() => sort(c.id)}>
                {c.label}<span class="arrow" aria-hidden="true">{sortBy === c.id ? (asc ? "▲" : "▼") : ""}</span>
              </button>
            </th>
          {/each}
          <th class="colour">Colour</th>
          <th aria-sort={sortBy === "hidden" ? (asc ? "ascending" : "descending") : "none"} class="hidden">
            <button type="button" class="sort" onclick={() => sort("hidden")}>
              Keep off “any app” faders<span class="arrow" aria-hidden="true">{sortBy === "hidden" ? (asc ? "▲" : "▼") : ""}</span>
            </button>
          </th>
        </tr>
      </thead>
      <tbody>
        {#each rows as key, i (key)}
          <tr
            class:selected={selected.includes(key)}
            aria-selected={selected.includes(key)}
            tabindex="0"
            onclick={(e) => pick(key, e)}
            onkeydown={(e) => rowKey(e, key, i)}
          >
            <td class="app">
              <span class="appcell">
                <AppIcon {key} name={own(key)} size={28} radius={7} color={cfg.colors[key]} />
                <span class="appname">{own(key)}</span>
              </span>
            </td>
            <td class="program" title={cfg.known_apps[key]?.path || undefined}>{key}</td>
            <td class="now">{nowText(key)}</td>
            <td class="name">
              <input
                class="field"
                value={cfg.names[key] ?? ""}
                placeholder={own(key)}
                aria-label="Name of {own(key)} on the console"
                onclick={(e) => e.stopPropagation()}
                onchange={(e) => api.setAppName(key, (e.currentTarget as HTMLInputElement).value)}
                onkeydown={(e) => e.key === "Enter" && (e.currentTarget as HTMLInputElement).blur()}
              />
            </td>
            <td class="colour">
              <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
              <span onclick={(e) => e.stopPropagation()}>
                <ColorField
                  compact
                  value={cfg.colors[key] ?? ""}
                  fallback={fallbackColor(key)}
                  label="Colour of {own(key)}"
                  onchange={(c) => api.setAppColor(key, c)}
                />
              </span>
            </td>
            <td class="hidden">
              <input
                type="checkbox"
                checked={hidden.has(key)}
                aria-label="Keep {own(key)} off “any app” faders"
                onclick={(e) => e.stopPropagation()}
                onchange={(e) => api.setHidden(key, (e.currentTarget as HTMLInputElement).checked)}
              />
            </td>
          </tr>
        {:else}
          <tr><td colspan="6" class="none">No apps seen yet: play some sound first.</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
  <div class="buttons">
    <button type="button" class="raised" onclick={add}>Add program…</button>
    <button type="button" class="raised" disabled={!selected.length} onclick={forget}>Forget selected</button>
  </div>
</div>

<style>
  .page {
    padding: 22px 29px 24px;
    display: flex;
    flex-direction: column;
    height: 100%;
    box-sizing: border-box;
  }

  .hint {
    margin-top: 6px;
    max-width: 820px;
  }

  .table-card {
    margin-top: 20px;
    padding: 6px 8px;
    flex: 1;
    min-height: 0;
    overflow: auto;
  }

  table {
    width: 100%;
    border-collapse: separate;
    border-spacing: 0;
  }

  th {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--card);
    text-align: left;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    padding: 8px 10px;
    white-space: nowrap;
    border-bottom: 1px solid var(--card-border);
  }

  .sort {
    border: none;
    background: none;
    padding: 0;
    color: inherit;
    font: inherit;
    display: inline-flex;
    gap: 4px;
  }

  .sort:hover {
    color: var(--text);
  }

  .arrow {
    font-size: 9px;
    width: 10px;
  }

  td {
    padding: 6px 10px;
    font-size: 14px;
    border-bottom: 1px solid #1c2027;
    vertical-align: middle;
  }

  tr {
    cursor: default;
  }

  tbody tr:hover td {
    background: #1a1f26;
  }

  tbody tr.selected td {
    background: #1f2d3f;
  }

  tbody tr:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .appcell {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .appname {
    font-weight: 500;
  }

  .program {
    color: var(--muted);
    font-size: 13px;
    max-width: 200px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .now {
    width: 70px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }

  .name .field {
    width: 100%;
    min-width: 140px;
    height: 32px;
  }

  td.hidden,
  th.hidden {
    text-align: center;
  }

  .none {
    color: var(--muted);
    padding: 20px 10px;
  }

  .buttons {
    margin-top: 12px;
    display: flex;
    gap: 8px;
  }
</style>
