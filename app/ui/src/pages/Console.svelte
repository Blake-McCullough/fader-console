<script lang="ts">
  // The Console page: the link, the console's own settings, smart home, knob and buttons,
  // and this PC.
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { confirm } from "../lib/dialogs.svelte";
  import { debounce } from "../lib/throttle";
  import type { Snapshot } from "../lib/types";

  let { snap }: { snap: Snapshot } = $props();

  const MAIN_SCREENS = [
    { value: "0", text: "3.2\" · 240×320 (ILI9341)" },
    { value: "1", text: "3.5\" · 320×480 (ST7796)" },
  ];
  const BUTTON_ACTIONS = [
    { value: "", text: "Nothing" },
    { value: "previous", text: "Previous track" },
    { value: "play_pause", text: "Play / pause" },
    { value: "next", text: "Next track" },
    { value: "stop", text: "Stop" },
    { value: "mute_master", text: "Mute master volume" },
    { value: "page_next", text: "Next page" },
    { value: "page_previous", text: "Previous page" },
  ];
  const CHECKS = [
    { key: "mainInvert", text: "Main screen colours inverted (3.5\" IPS screens usually need this)" },
    { key: "mainFlip", text: "Main screen upside down" },
    { key: "faderInvert", text: "Fader screen colours inverted (most 0.96\" screens need this)" },
  ];

  const cfg = $derived(snap.config);
  const cs = $derived(snap.console_settings);
  const info = $derived(snap.console_info);

  // ------------------------------------------------------------ waiting for the console
  let attachedAt = $state(0);
  let now = $state(Date.now());
  onMount(() => {
    const t = setInterval(() => (now = Date.now()), 500);
    return () => clearInterval(t);
  });
  $effect(() => {
    if (!snap.attached) attachedAt = 0;
    else if (!attachedAt) attachedAt = Date.now();
  });
  const note = $derived.by(() => {
    if (snap.restarting) return "The console is restarting…";
    if (!snap.attached) return "Connect the console to change these.";
    if (!snap.settings_loaded) {
      if (attachedAt && now - attachedAt > 4000)
        return "The console's firmware is too old for this. Update it from the console's menu (hold the knob → Check for updates).";
      return "Reading the console's settings…";
    }
    return "";
  });

  // ------------------------------------------------------------ console settings
  // A value the user is changing (sent 350 ms after it stops changing) or holding (focused)
  // is shown instead of the console's.
  let pending = $state<Record<string, string>>({});
  let frozen = $state<Record<string, string>>({});
  const senders: Record<string, ReturnType<typeof debounce<number>>> = {};

  function shown(key: string): string {
    return pending[key] ?? frozen[key] ?? cs[key] ?? "";
  }

  function later(key: string, value: number) {
    pending[key] = String(value);
    senders[key] ??= debounce<number>((v) => {
      api.changeSetting(key, v).finally(() => setTimeout(() => delete pending[key], 300));
    }, 350);
    senders[key].push(value);
  }

  function hold(key: string, on: boolean) {
    if (on) frozen[key] = shown(key);
    else delete frozen[key];
  }

  function clampInput(e: Event, lo: number, hi: number): number {
    const n = Math.round(Number((e.currentTarget as HTMLInputElement).value));
    return Math.max(lo, Math.min(hi, Number.isFinite(n) ? n : lo));
  }

  async function toggled(key: string, e: Event) {
    const box = e.currentTarget as HTMLInputElement;
    const on = box.checked;
    if (key === "bluetooth" && !on && snap.connection?.kind === "ble") {
      const ok = await confirm(
        "Bluetooth",
        "You're connected over Bluetooth, so turning it off disconnects this PC until the console is plugged in over USB. Turn it off?",
      );
      if (!ok) {
        box.checked = true;
        return;
      }
    }
    api.changeSetting(key, on);
  }

  async function mainScreen(e: Event) {
    const select = e.currentTarget as HTMLSelectElement;
    const value = select.value;
    if (value === cs.mainScreen) return;
    if (await confirm("Main screen", "The console restarts to switch its main screen. Switch now?")) {
      api.changeSetting("mainScreen", value);
    } else {
      select.value = cs.mainScreen ?? "0";
    }
  }

  // ------------------------------------------------------------ sliders wired the other way round
  // A bitmask: fader 1 is bit 0. Older firmware doesn't have the setting. What was just sent
  // counts until the console says it back, so two quick ticks don't undo each other.
  let revSent = $state<number | null>(null);
  const reverse = $derived(revSent ?? Number(cs.faderReverse ?? 0));
  $effect(() => {
    if (revSent !== null && Number(cs.faderReverse ?? 0) === revSent) revSent = null;
  });
  function setReverse(n: number, on: boolean) {
    const mask = on ? reverse | (1 << n) : reverse & ~(1 << n);
    revSent = mask;
    api.changeSetting("faderReverse", mask);
  }

  // ------------------------------------------------------------ the console's firmware
  const cu = $derived(snap.console_update);
  const fwBusy = $derived(!!cu && (cu.stage === "downloading" || cu.stage === "sending"));
  const fwPct = $derived(cu ? Math.round(cu.progress * 100) : 0);

  // ------------------------------------------------------------ the console's Wi-Fi
  let ssid = $state("");
  let ssidEdited = $state(false);
  let ssidFocused = $state(false);
  let wifiPass = $state("");
  let joining = $state(false);
  $effect(() => {
    const saved = cs.wifiSsid ?? "";
    if (!ssidFocused && !ssidEdited) ssid = saved;
  });
  const canSetWifi = $derived("wifiSsid" in cs);

  async function joinWifi() {
    joining = true;
    try {
      if (wifiPass) await api.changeSetting("wifiPass", wifiPass);
      // sent even when it's the same: the console joins again
      await api.changeSetting("wifiSsid", ssid.trim());
      wifiPass = "";
      ssidEdited = false;
    } finally {
      setTimeout(() => (joining = false), 1500);
    }
  }

  // ------------------------------------------------------------ smart home
  let url = $state("");
  let urlEdited = $state(false);
  let urlFocused = $state(false);
  let token = $state("");
  let ticks = $state<Record<string, boolean>>({});
  let areasEdited = $state(false);

  $effect(() => {
    const haUrl = cs.haUrl ?? "";
    if (!urlFocused && !urlEdited) url = haUrl;
  });
  $effect(() => {
    // the checklist follows the console unless there are unsaved ticks
    const hide = new Set((cs.hiddenAreas ?? "").split(",").filter(Boolean));
    const fresh: Record<string, boolean> = {};
    for (const a of snap.areas) fresh[a.id] = !hide.has(a.id);
    if (!areasEdited) ticks = fresh;
  });

  const haText = $derived(
    ({ online: "connected", offline: "can't reach it right now", off: "not set up" } as Record<string, string>)[
      info.ha ?? ""
    ] ?? "…",
  );
  const wifiText = $derived(
    !info.wifi || info.wifi === "-" ? "not connected" : `${info.wifi} (${info.ip ?? ""})`,
  );

  async function saveHome() {
    const changes: [string, string][] = [];
    const u = url.trim();
    if (u !== (cs.haUrl ?? "")) changes.push(["haUrl", u]);
    if (token.trim()) {
      changes.push(["haToken", token.trim()]);
      token = "";
    }
    if (areasEdited) {
      const hidden = snap.areas
        .filter((a) => !ticks[a.id])
        .map((a) => a.id)
        .join(",");
      if (hidden !== (cs.hiddenAreas ?? "")) changes.push(["hiddenAreas", hidden]);
      areasEdited = false;
    }
    urlEdited = false;
    for (const [key, value] of changes) await api.changeSetting(key, value);
  }

  // ------------------------------------------------------------ knob, buttons, this PC
  function setButton(n: string, action: string) {
    const buttons = { ...cfg.buttons };
    if (action) buttons[n] = action;
    else delete buttons[n];
    api.setConfig("buttons", buttons);
  }

  let autostartError = $state("");
  async function autostart(e: Event) {
    const box = e.currentTarget as HTMLInputElement;
    autostartError = "";
    try {
      await api.setAutostart(box.checked);
    } catch (err) {
      box.checked = !box.checked;
      autostartError = `Couldn't change that: ${err}`;
    }
  }
</script>

<div class="page">
  <h1 class="page-title">Console</h1>

  <section class="card" aria-labelledby="conn-title">
    <h2 id="conn-title">Connection</h2>
    <div class="state" aria-live="polite">
      <p>{snap.status}</p>
      {#if snap.console_version}
        <p>Console firmware {snap.console_version}{#if info.temp} · {info.temp} °C{/if}</p>
      {/if}
      {#if snap.attached && snap.mode === "home"}
        <p>The console is in smart home mode: switch it to PC volume in its menu.</p>
      {/if}
    </div>
    <fieldset>
      <legend class="visually-hidden">How to reach the console</legend>
      {#each [["auto", "Automatic: USB, then Bluetooth"], ["usb", "USB only"], ["ble", "Bluetooth only"]] as [value, text] (value)}
        <label class="opt">
          <input
            type="radio"
            name="transport"
            {value}
            checked={cfg.transport === value}
            onchange={() => api.setConfig("transport", value)}
          />
          {text}
        </label>
      {/each}
    </fieldset>
    <label class="opt">
      <input
        type="checkbox"
        checked={cfg.use_bluetooth}
        onchange={(e) => api.setConfig("use_bluetooth", (e.currentTarget as HTMLInputElement).checked)}
      />
      In automatic mode, use Bluetooth when USB isn't plugged in
    </label>
    <div class="buttons">
      <button type="button" class="raised" onclick={() => api.reconnect()}>Reconnect</button>
      <button type="button" class="raised" onclick={() => api.forgetBle()}>Forget Bluetooth console</button>
    </div>
    <div class="fw" aria-live="polite">
      {#if fwBusy && cu}
        <p>
          {cu.stage === "downloading" ? "Downloading" : "Sending the console"} firmware {cu.version}… {fwPct}%
        </p>
        <div
          class="bar"
          role="progressbar"
          aria-label="Console update"
          aria-valuemin="0"
          aria-valuemax="100"
          aria-valuenow={fwPct}
        >
          <div style:width="{fwPct}%"></div>
        </div>
        <p class="hint">Keep the console plugged in. The faders still work; it restarts once it's done.</p>
      {:else}
        {#if snap.console_latest}<p>Console firmware {snap.console_latest} is out.</p>{/if}
        {#if cu?.message}<p class:err={cu.stage === "failed"}>{cu.message}</p>{/if}
        {#if info.update && !cu}<p class="small">The console's own check: {info.update}</p>{/if}
        <div class="buttons">
          <button
            type="button"
            class="raised"
            class:primary={!!snap.console_latest}
            disabled={!snap.attached || !snap.settings_loaded}
            title="Over USB the app sends the console its new firmware; otherwise the console fetches it over its Wi-Fi"
            onclick={() => api.updateConsole()}
            >{snap.console_latest ? `Update the console to ${snap.console_latest}` : "Check the console for updates"}</button
          >
        </div>
      {/if}
    </div>
    <p class="hint">
      Over Bluetooth the console only talks to the first PC that connects. To move it to another PC, use “Pair new PC”
      in the console's menu (hold the knob).
    </p>
  </section>

  <section class="card" aria-labelledby="hw-title">
    <h2 id="hw-title">Sliders and knob</h2>
    {#if note}
      <p class="hint" role="status">{note}</p>
    {:else}
      {#if "faderReverse" in cs}
        <div class="reverse" role="group" aria-labelledby="rev-title">
          <span id="rev-title" class="group-label">Reverse a slider</span>
          {#each [0, 1, 2, 3] as n (n)}
            <label class="opt">
              <input
                type="checkbox"
                checked={(reverse & (1 << n)) !== 0}
                onchange={(e) => setReverse(n, (e.currentTarget as HTMLInputElement).checked)}
              />
              Fader {n + 1}
            </label>
          {/each}
        </div>
        <p class="hint">
          Tick a fader whose slider reads 100% at the bottom (its track is wired the other way round). Its motor follows
          by itself.
        </p>
      {/if}
      <label class="opt" class:off={!("encReverse" in cs)}>
        <input
          type="checkbox"
          checked={cs.encReverse === "1"}
          disabled={!("encReverse" in cs)}
          onchange={(e) => toggled("encReverse", e)}
        />
        Reverse the knob (if turning it clockwise turns the volume down)
      </label>
      {#if !("faderReverse" in cs) || !("encReverse" in cs)}
        <div class="old-firmware" role="status">
          <p>
            The console's firmware ({snap.console_version ?? "?"}) is too old for
            {"faderReverse" in cs ? "reversing the knob" : "reversing the sliders and the knob"}. It
            updates itself every few hours; to update it now:
          </p>
          <button type="button" class="raised primary" onclick={() => api.updateConsole()}
            >Update the console now</button
          >
          {#if info.update}<span class="small">{info.update}</span>{/if}
        </div>
      {/if}
      <div class="form">
        <label for="cs-enc">Knob steps per click</label>
        <input
          id="cs-enc"
          class="field num"
          type="number"
          min="1"
          max="8"
          title="4 for most EC11 encoders; 2 if it skips"
          value={shown("encSteps")}
          onfocus={() => hold("encSteps", true)}
          onblur={() => hold("encSteps", false)}
          oninput={(e) => later("encSteps", clampInput(e, 1, 8))}
        />
      </div>
      <p class="hint">4 for most knobs. If it takes two clicks to move one step, lower it; if one click moves two steps, raise it.</p>
    {/if}
  </section>

  <section class="card" aria-labelledby="set-title">
    <h2 id="set-title">Console settings</h2>
    {#if note}
      <p class="hint" role="status">{note}</p>
    {:else}
      <div class="form">
        <label for="cs-backlight">Screen brightness</label>
        <div class="slide">
          <input
            id="cs-backlight"
            type="range"
            min="10"
            max="255"
            value={shown("backlight")}
            onfocus={() => hold("backlight", true)}
            onblur={() => hold("backlight", false)}
            oninput={(e) => later("backlight", clampInput(e, 10, 255))}
          />
          <span class="val">{shown("backlight")}</span>
        </div>

        <label for="cs-main">Main screen</label>
        <select id="cs-main" class="field" value={cs.mainScreen ?? "0"} onchange={mainScreen}>
          {#each MAIN_SCREENS as m (m.value)}
            <option value={m.value}>{m.text}</option>
          {/each}
        </select>

        {#each CHECKS as c (c.key)}
          <label class="opt wide">
            <input type="checkbox" checked={cs[c.key] === "1"} onchange={(e) => toggled(c.key, e)} />
            {c.text}
          </label>
        {/each}


        <label for="cs-leds">RGB LEDs on the strip</label>
        <input
          id="cs-leds"
          class="field num"
          type="number"
          min="0"
          max="200"
          value={shown("ledCount")}
          onfocus={() => hold("ledCount", true)}
          onblur={() => hold("ledCount", false)}
          oninput={(e) => later("ledCount", clampInput(e, 0, 200))}
        />

        <label for="cs-ledb">LED brightness</label>
        <div class="slide">
          <input
            id="cs-ledb"
            type="range"
            min="0"
            max="255"
            value={shown("ledBrightness")}
            onfocus={() => hold("ledBrightness", true)}
            onblur={() => hold("ledBrightness", false)}
            oninput={(e) => later("ledBrightness", clampInput(e, 0, 255))}
          />
          <span class="val">{shown("ledBrightness")}</span>
        </div>

        <label class="opt wide">
          <input type="checkbox" checked={cs.bluetooth === "1"} onchange={(e) => toggled("bluetooth", e)} />
          Bluetooth link to the PC
        </label>
        <label class="opt wide">
          <input type="checkbox" checked={cs.autoUpdate === "1"} onchange={(e) => toggled("autoUpdate", e)} />
          Install console firmware updates automatically
        </label>
      </div>
    {/if}
  </section>

  <section class="card" aria-labelledby="wifi-title">
    <h2 id="wifi-title">Console Wi-Fi</h2>
    {#if note}
      <p class="hint" role="status">{note}</p>
    {:else}
      <p class="small status" aria-live="polite">Now: {wifiText}</p>
      {#if canSetWifi}
        <div class="form">
          <label for="wifi-ssid">Network name</label>
          <input
            id="wifi-ssid"
            class="field"
            autocomplete="off"
            spellcheck="false"
            placeholder="your Wi-Fi's name"
            bind:value={ssid}
            onfocus={() => (ssidFocused = true)}
            onblur={() => (ssidFocused = false)}
            oninput={() => (ssidEdited = true)}
          />
          <label for="wifi-pass">Password</label>
          <input
            id="wifi-pass"
            class="field"
            type="password"
            autocomplete="off"
            placeholder={cs.wifiPass === "1" ? "(saved: leave blank to keep it)" : "the Wi-Fi password"}
            bind:value={wifiPass}
          />
        </div>
        <div class="buttons">
          <button type="button" class="raised primary" disabled={!ssid.trim() || joining} onclick={joinWifi}
            >{joining ? "Joining…" : "Join this network"}</button
          >
        </div>
        <p class="hint">
          The console needs Wi-Fi for smart home mode and to update itself. 2.4 GHz networks only. If it can't join, it
          opens its own “Fader Console Setup” network after 30 seconds: join that from a phone and go to 192.168.4.1.
        </p>
      {:else}
        <p class="hint">
          Update the console's firmware to set its Wi-Fi from here. Until then: join the “Fader Console Setup” network
          from a phone and go to 192.168.4.1.
        </p>
      {/if}
    {/if}
  </section>

  <section class="card" aria-labelledby="home-title">
    <h2 id="home-title">Smart home</h2>
    {#if note}
      <p class="hint" role="status">{note}</p>
    {:else}
      <p class="small status">Home Assistant: {haText}</p>
      <div class="form">
        <label for="ha-url">Home Assistant address</label>
        <input
          id="ha-url"
          class="field"
          placeholder="http://homeassistant.local:8123"
          bind:value={url}
          onfocus={() => (urlFocused = true)}
          onblur={() => (urlFocused = false)}
          oninput={() => (urlEdited = true)}
        />
        <label for="ha-token">Long-lived access token</label>
        <input
          id="ha-token"
          class="field"
          type="password"
          autocomplete="off"
          placeholder={cs.haToken === "1" ? "(saved: leave blank to keep it)" : "paste the token here"}
          bind:value={token}
        />
      </div>
      <p class="hint">Make a token in Home Assistant: your profile → Security → Long-lived access tokens.</p>
      <h3 id="areas-title">Areas shown on the console</h3>
      <ul class="areas" aria-labelledby="areas-title">
        {#each snap.areas as a (a.id)}
          <li>
            <label class="opt">
              <input
                type="checkbox"
                checked={ticks[a.id] ?? true}
                onchange={(e) => {
                  ticks[a.id] = (e.currentTarget as HTMLInputElement).checked;
                  areasEdited = true;
                }}
              />
              {a.name}
            </label>
          </li>
        {:else}
          <li class="none">No areas yet: the console lists them once it's connected to Home Assistant.</li>
        {/each}
      </ul>
      <div class="buttons">
        <button type="button" class="raised primary" onclick={saveHome}>Save smart home settings</button>
        <button type="button" class="raised" onclick={() => api.reloadConsoleSettings()}>Refresh areas</button>
      </div>
    {/if}
  </section>

  <section class="card" aria-labelledby="knob-title">
    <h2 id="knob-title">Knob and buttons</h2>
    <div class="knob-row">
      <label for="knob">Knob</label>
      <select id="knob" class="field" value={cfg.knob} onchange={(e) => api.setConfig("knob", (e.currentTarget as HTMLSelectElement).value)}>
        <option value="master">Turn: master volume · press and turn: pages</option>
        <option value="pages">Turn: pages · press and turn: master volume</option>
      </select>
      <label for="knob-step">Master volume per click</label>
      <span class="step">
        <input
          id="knob-step"
          class="field num"
          type="number"
          min="1"
          max="10"
          value={cfg.knob_step || 2}
          onchange={(e) => api.setConfig("knob_step", clampInput(e, 1, 10))}
        />
        %
      </span>
    </div>
    <p class="hint">
      Clicking the knob mutes the master volume. Holding it (without turning) opens the console's menu. Buttons 1–4 mute
      and unmute what's on the fader above them.
    </p>
    <div class="button-grid">
      {#each [5, 6, 7, 8, 9, 10, 11, 12] as n (n)}
        <label for="btn-{n}">Button {n}</label>
        <select
          id="btn-{n}"
          class="field"
          value={cfg.buttons[String(n)] ?? ""}
          onchange={(e) => setButton(String(n), (e.currentTarget as HTMLSelectElement).value)}
        >
          {#each BUTTON_ACTIONS as a (a.value)}
            <option value={a.value}>{a.text}</option>
          {/each}
        </select>
      {/each}
    </div>
  </section>

  <section class="card" aria-labelledby="pc-title">
    <h2 id="pc-title">This PC</h2>
    <label class="opt">
      <input type="checkbox" checked={snap.autostart ?? false} onchange={autostart} />
      Start Fader Console when I log in
    </label>
    {#if autostartError}<p class="hint" role="alert">{autostartError}</p>{/if}
    <label class="opt">
      <input
        type="checkbox"
        checked={cfg.show_covers}
        onchange={(e) => api.setConfig("show_covers", (e.currentTarget as HTMLInputElement).checked)}
      />
      Show what's playing (song, artist and cover) on the console's main screen
    </label>
    <label class="opt">
      <input
        type="checkbox"
        checked={cfg.volume_overlay}
        onchange={(e) => api.setConfig("volume_overlay", (e.currentTarget as HTMLInputElement).checked)}
      />
      Show the volume at the top of the screen when I change it on the console
    </label>
  </section>
</div>

<style>
  .page {
    padding: 22px 29px 32px;
    display: flex;
    flex-direction: column;
    gap: 16px;
    max-width: 980px;
  }

  .card {
    padding: 20px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  h2 {
    margin: 0;
    font-family: var(--display);
    font-size: 18px;
    font-weight: 600;
  }

  h3 {
    margin: 4px 0 0;
    font-size: 14px;
    font-weight: 600;
  }

  .state p {
    margin: 0;
    font-size: 14px;
  }

  .state p + p {
    color: var(--muted);
    font-size: 13px;
  }

  fieldset {
    border: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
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
    flex-wrap: wrap;
    gap: 8px;
  }

  .form {
    display: grid;
    grid-template-columns: 210px minmax(0, 420px);
    align-items: center;
    gap: 12px 16px;
  }

  .form > label:not(.opt) {
    font-size: 14px;
  }

  .form .wide {
    grid-column: 1 / -1;
  }

  .slide {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .slide input {
    flex: 1;
    accent-color: var(--accent);
  }

  .val {
    width: 34px;
    text-align: right;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }

  .num {
    width: 110px;
  }

  .reverse {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 18px;
  }

  .group-label {
    font-size: 14px;
    margin-right: 6px;
  }

  .fw {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .fw p {
    margin: 0;
    font-size: 14px;
  }

  .fw .err {
    color: var(--mute-text);
  }

  .bar {
    height: 6px;
    border-radius: 3px;
    background: var(--track);
    overflow: hidden;
    max-width: 420px;
  }

  .bar div {
    height: 100%;
    background: var(--accent);
    transition: width 0.2s linear;
  }

  .opt.off {
    opacity: 0.5;
    cursor: default;
  }

  .old-firmware {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    padding: 12px 14px;
    border-radius: 10px;
    background: var(--raised);
    border: 1px solid var(--raised-border);
  }

  .old-firmware p {
    flex-basis: 100%;
    margin: 0;
    font-size: 13px;
  }


  .status {
    margin: 0;
  }

  .areas {
    list-style: none;
    margin: 0;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-height: 220px;
    overflow-y: auto;
    background: var(--raised);
    border: 1px solid var(--raised-border);
    border-radius: 10px;
  }

  .none {
    color: var(--muted);
    font-size: 13px;
  }

  .knob-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 12px;
    font-size: 14px;
  }

  .knob-row select {
    min-width: 330px;
  }

  .step {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .step .num {
    width: 80px;
  }

  .button-grid {
    display: grid;
    grid-template-columns: auto 1fr auto 1fr;
    align-items: center;
    gap: 10px 14px;
    font-size: 14px;
  }
</style>
