// The main window against a pretend engine. The first five tests are pc/tests/test_ui.py's,
// one for one.
import { clearMocks } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, test } from "vitest";
import App from "../App.svelte";
import { nav } from "../lib/nav.svelte";
import { live } from "../lib/state.svelte";
import { dialogs } from "../lib/dialogs.svelte";
import { fakeSnapshot } from "../dev/fakeState";
import { pretendEngine, settle } from "./engine";

beforeEach(() => {
  nav.page = "faders";
  nav.group = { collection: null, joined: null };
  live.snap = null;
  live.screens = {};
  dialogs.current = null;
});
afterEach(() => {
  cleanup();
  clearMocks();
});

async function openPage(name: string) {
  await fireEvent.click(screen.getByRole("button", { name }));
  await settle();
}

function strip(n: number) {
  return screen.getByRole("region", { name: `Fader ${n}` });
}

/** Opens a menu entry path, e.g. ["Change fader 2", "Collection", "Games"]. */
async function choose(button: HTMLElement, ...path: string[]) {
  await fireEvent.click(button);
  await settle();
  for (const label of path) {
    const items = screen.getAllByRole("menuitem", { name: label });
    await fireEvent.click(items[items.length - 1]);
    await settle();
  }
}

// ---------------------------------------------------------------- test_ui.py

test("every page opens", async () => {
  pretendEngine();
  render(App);
  await settle();
  expect(screen.getByRole("heading", { name: "Faders" })).toBeInTheDocument();
  // the faders start on apps; the master is the knob
  expect(within(strip(1)).getByTitle("Spotify")).toBeInTheDocument();
  for (const [button, title] of [
    ["Collections", "Collections"],
    ["Joined apps", "Joined apps"],
    ["Apps", "Apps"],
    ["Console", "Console"],
    ["Updates", "Updates"],
    ["Faders", "Faders"],
  ]) {
    await openPage(button);
    expect(screen.getByRole("heading", { level: 1, name: title })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: button })).toHaveAttribute("aria-current", "page");
  }
});

test("the window tells the app which page it has open", async () => {
  const engine = pretendEngine();
  render(App);
  await settle();
  await openPage("Console");
  await openPage("Apps");
  expect(engine.sent("window_page")).toEqual([{ page: "faders" }, { page: "console" }, { page: "apps" }]);
});

test("assign a collection and drag a fader", async () => {
  const engine = pretendEngine();
  render(App);
  await settle();
  await choose(screen.getByRole("button", { name: /Change fader 4/ }), "Collection", "Games");
  expect(engine.sent("set_slot")).toEqual([{ page: 0, fader: 3, slot: { type: "collection", id: "games" } }]);

  // the engine resolves it to the game that's running
  await engine.publish((s) => {
    s.config.pages[0].faders[3] = { type: "collection", id: "games" };
    s.pages[0].faders[3] = {
      slot: { type: "collection", id: "games" },
      fader: { ...s.pages[0].faders[1].fader!, name: "Game", keys: ["game.exe"], icon_key: "game.exe" },
    };
  });
  expect(within(strip(4)).getByTitle("Game")).toBeInTheDocument();
  expect(within(strip(4)).getByText("GAMES")).toBeInTheDocument();
  expect(within(strip(4)).getByText("Games collection")).toBeInTheDocument();

  // dragging to the middle sets the volume
  const fader = within(strip(4)).getByRole("slider", { name: /Fader 4/ });
  await fireEvent.input(fader, { target: { value: "50" } });
  await fireEvent.change(fader, { target: { value: "50" } });
  await settle();
  expect(engine.sent("set_from_window").slice(-1)[0]).toEqual({ page: 0, fader: 3, value: 50 });
});

test("new joined group", async () => {
  const engine = pretendEngine(fakeSnapshot(), { create_group: "j000001" });
  render(App);
  await settle();
  await openPage("Joined apps");
  await fireEvent.click(screen.getByRole("button", { name: "New" }));
  await settle();
  const dialog = screen.getByRole("dialog", { name: "New group" });
  const input = within(dialog).getByLabelText("Name (shown on the console)");
  await fireEvent.input(input, { target: { value: "Music" } });
  await fireEvent.click(within(dialog).getByRole("button", { name: "OK" }));
  await settle();
  expect(engine.sent("create_group")).toEqual([{ kind: "joined", name: "Music" }]);

  const group = { id: "j000001", name: "Music", apps: [] as string[], color: "" };
  await engine.publish((s) => s.config.joined.push(group));
  expect(screen.getByRole("option", { name: "Music", selected: true })).toBeInTheDocument();

  await choose(screen.getByRole("button", { name: "Add app" }), "Spotify");
  expect(engine.sent("update_group").slice(-1)[0]).toEqual({ kind: "joined", id: "j000001", changes: { apps: ["spotify"] } });
  await engine.publish((s) => (s.config.joined[1].apps = ["spotify"]));
  // apps already in it aren't offered again
  await fireEvent.click(screen.getByRole("button", { name: "Add app" }));
  await settle();
  expect(screen.queryByRole("menuitem", { name: "Spotify" })).not.toBeInTheDocument();
  await fireEvent.click(screen.getByRole("menuitem", { name: "Steam" }));
  await settle();
  expect(engine.sent("update_group").slice(-1)[0]).toEqual({
    kind: "joined",
    id: "j000001",
    changes: { apps: ["spotify", "steam"] },
  });
  await engine.publish((s) => (s.config.joined[1].apps = ["spotify", "steam"]));
  const apps = screen.getByRole("listbox", { name: "Apps in “Music”" });
  expect(within(apps).getAllByRole("option")).toHaveLength(2);
  expect(screen.getByText("Running now: Spotify, Steam")).toBeInTheDocument();
  expect(screen.getByText("Not on a fader yet: choose it under Faders → Change…")).toBeInTheDocument();
});

test("console settings and smart home fill from the engine and send SET", async () => {
  const engine = pretendEngine();
  render(App);
  await settle();
  await openPage("Console");
  expect(screen.getByLabelText("Screen brightness")).toHaveValue("120");
  expect(screen.getByLabelText(/Fader screen colours inverted/)).toBeChecked();
  expect(screen.getByLabelText("Main screen upside down")).not.toBeChecked();
  expect(screen.getByLabelText("RGB LEDs on the strip")).toHaveValue(8);
  expect(screen.getByLabelText("Main screen")).toHaveValue("0");
  expect(screen.getByLabelText("Home Assistant address")).toHaveValue("http://ha:8123");
  expect(screen.getByText(/Now: Home \(10\.0\.0\.5\)/)).toBeInTheDocument();
  expect(screen.getByText(/Home Assistant: connected/)).toBeInTheDocument();
  expect(screen.getByLabelText("Long-lived access token")).toHaveAttribute(
    "placeholder",
    "(saved: leave blank to keep it)",
  );
  const areas = screen.getByRole("list", { name: "Areas shown on the console" });
  expect(within(areas).getAllByRole("checkbox")).toHaveLength(2);
  expect(within(areas).getByLabelText("Kitchen")).toBeChecked();
  expect(within(areas).getByLabelText("Garage")).not.toBeChecked();

  // checkboxes are sent at once
  await fireEvent.click(screen.getByLabelText("Main screen upside down"));
  await settle();
  expect(engine.sent("change_setting")).toContainEqual({ key: "mainFlip", value: true });
  // numbers 350 ms after they stop changing
  const leds = screen.getByLabelText("RGB LEDs on the strip");
  await fireEvent.input(leds, { target: { value: "11" } });
  await fireEvent.input(leds, { target: { value: "12" } });
  expect(engine.sent("change_setting").filter((c) => c.key === "ledCount")).toEqual([]);
  await new Promise((r) => setTimeout(r, 400));
  expect(engine.sent("change_setting").filter((c) => c.key === "ledCount")).toEqual([{ key: "ledCount", value: 12 }]);

  // smart home: only what changed, and the token box is cleared
  await fireEvent.click(within(areas).getByLabelText("Garage"));
  const token = screen.getByLabelText("Long-lived access token");
  await fireEvent.input(token, { target: { value: "abc" } });
  await fireEvent.click(screen.getByRole("button", { name: "Save smart home settings" }));
  await settle();
  const sent = engine.sent("change_setting");
  expect(sent).toContainEqual({ key: "hiddenAreas", value: "" });
  expect(sent).toContainEqual({ key: "haToken", value: "abc" });
  expect(sent.some((c) => c.key === "haUrl")).toBe(false);
  expect(token).toHaveValue("");
});

test("old firmware: the knob setting says so and offers the update", async () => {
  const snap = fakeSnapshot();
  delete snap.console_settings.encReverse;
  snap.console_version = "0.4.2";
  const engine = pretendEngine(snap);
  render(App);
  await settle();
  await openPage("Console");
  expect(screen.getByLabelText(/Reverse the knob/)).toBeDisabled();
  expect(screen.getByText(/firmware \(0\.4\.2\) is too old for reversing the knob/)).toBeInTheDocument();
  await fireEvent.click(screen.getByRole("button", { name: "Update the console now" }));
  await settle();
  expect(engine.sent("update_console")).toHaveLength(1);
});

test("sliders wired the other way round, the console's Wi-Fi and its updates", async () => {
  const engine = pretendEngine();
  render(App);
  await settle();
  await openPage("Console");
  // fader 2 is reversed (bit 1)
  const reversed = screen.getByRole("group", { name: "Reverse a slider" });
  expect(within(reversed).getByLabelText("Fader 2")).toBeChecked();
  expect(within(reversed).getByLabelText("Fader 1")).not.toBeChecked();
  await fireEvent.click(within(reversed).getByLabelText("Fader 4"));
  await settle();
  expect(engine.sent("change_setting")).toContainEqual({ key: "faderReverse", value: 2 | 8 });
  // a second tick before the console says it back keeps the first
  await fireEvent.click(within(reversed).getByLabelText("Fader 1"));
  await settle();
  expect(engine.sent("change_setting")).toContainEqual({ key: "faderReverse", value: 1 | 2 | 8 });
  // and the knob
  const knob = screen.getByLabelText(/Reverse the knob/);
  expect(knob).not.toBeChecked();
  await fireEvent.click(knob);
  await settle();
  expect(engine.sent("change_setting")).toContainEqual({ key: "encReverse", value: true });

  // Wi-Fi: the password only when one is typed, then the name (which makes it join)
  const name = screen.getByLabelText("Network name");
  expect(name).toHaveValue("Home");
  const pass = screen.getByLabelText("Password");
  expect(pass).toHaveAttribute("placeholder", "(saved: leave blank to keep it)");
  await fireEvent.input(name, { target: { value: "Upstairs" } });
  await fireEvent.input(pass, { target: { value: "hunter 2" } });
  await fireEvent.click(screen.getByRole("button", { name: "Join this network" }));
  await settle();
  const wifi = engine.sent("change_setting").filter((c) => String(c.key).startsWith("wifi"));
  expect(wifi).toEqual([
    { key: "wifiPass", value: "hunter 2" },
    { key: "wifiSsid", value: "Upstairs" },
  ]);
  expect(pass).toHaveValue("");

  // updates
  expect(screen.getByText("The console's own check: Up to date (0.4.1)")).toBeInTheDocument();
  await fireEvent.click(screen.getByRole("button", { name: "Check the console for updates" }));
  await settle();
  expect(engine.sent("update_console")).toHaveLength(1);
  // a newer release: the button says so, and the update shows how far it got
  await engine.publish((s) => (s.console_latest = "0.4.8"));
  await fireEvent.click(screen.getByRole("button", { name: "Update the console to 0.4.8" }));
  await engine.publish(
    (s) => (s.console_update = { version: "0.4.8", stage: "sending", progress: 0.42, message: "" }),
  );
  expect(screen.getByText(/Sending the console firmware 0\.4\.8… 42%/)).toBeInTheDocument();
  expect(screen.getByRole("progressbar", { name: "Console update" })).toHaveAttribute("aria-valuenow", "42");
  await engine.publish(
    (s) =>
      (s.console_update = {
        version: "0.4.8",
        stage: "failed",
        progress: 0,
        message: "The update didn't go through: the console stopped answering.",
      }),
  );
  expect(screen.getByText(/didn't go through/)).toBeInTheDocument();
});

test("the screens show the console's previews", async () => {
  const engine = pretendEngine();
  render(App);
  await settle();
  expect(engine.sent("set_preview").slice(-1)[0]).toEqual({ on: true });
  // 129 red pixels, like the Python test
  const red = btoa(String.fromCharCode(...new Array(129).fill([0x00, 0xf8]).flat()));
  await engine.screens({ "1": { width: 1, height: 129, data: red }, "0": { width: 1, height: 129, data: red } });
  expect(within(strip(1)).getByRole("img", { name: "Fader 1 screen on the console" })).toBeInTheDocument();
  expect(within(strip(2)).getByRole("img", { name: "Fader 2 screen (drawn)" })).toBeInTheDocument();
  expect(screen.getByRole("img", { name: "The console's main screen" })).toBeInTheDocument();
  // other pages don't want them
  await openPage("Apps");
  expect(engine.sent("set_preview").slice(-1)[0]).toEqual({ on: false });
});

// ---------------------------------------------------------------- more

test("faders move by 1 with the arrows and by 10 with Page Up / Page Down", async () => {
  const engine = pretendEngine();
  render(App);
  await settle();
  const fader = within(strip(1)).getByRole("slider", { name: /Fader 1: Spotify/ });
  expect(fader).toHaveValue("80");
  await fireEvent.keyDown(fader, { key: "ArrowUp" });
  await fireEvent.keyDown(fader, { key: "PageDown" });
  await fireEvent.keyDown(fader, { key: "PageDown" });
  await new Promise((r) => setTimeout(r, 60));
  await settle();
  expect(engine.sent("set_from_window").map((a) => a.value)).toEqual([81, 71, 61]);
  expect(fader).toHaveValue("61");
  // the master too
  const master = screen.getByRole("slider", { name: "Master volume" });
  await fireEvent.keyDown(master, { key: "PageUp" });
  expect(engine.sent("set_master")).toEqual([{ value: 70 }]);
  // idle faders can't be moved
  await fireEvent.click(screen.getByRole("tab", { name: "Streaming" }));
  await settle();
  expect(within(strip(1)).getByRole("slider")).toBeDisabled();
  expect(within(strip(1)).getAllByText("not running").length).toBeGreaterThan(0);
});

test("dragging sends at most about 25 updates a second, and the last one", async () => {
  const engine = pretendEngine();
  render(App);
  await settle();
  const fader = within(strip(2)).getByRole("slider");
  for (let v = 10; v <= 60; v++) await fireEvent.input(fader, { target: { value: String(v) } });
  await new Promise((r) => setTimeout(r, 60));
  const values = engine.sent("set_from_window").map((a) => a.value);
  expect(values.length).toBeLessThan(5);
  expect(values.slice(-1)[0]).toBe(60);
});

test("mute buttons and the strips say what they are", async () => {
  const engine = pretendEngine();
  render(App);
  await settle();
  expect(within(strip(3)).getByText("Joined: Discord + TeamSpeak")).toBeInTheDocument();
  expect(within(strip(3)).getByText("MUTE")).toBeInTheDocument();
  expect(within(strip(3)).getByText("Muted")).toBeInTheDocument();
  expect(within(strip(1)).getByText("One app · song cover shown")).toBeInTheDocument();
  expect(within(strip(4)).getByText("ANY")).toBeInTheDocument();
  await fireEvent.click(within(strip(3)).getByRole("button", { name: "Unmute Discord" }));
  expect(engine.sent("toggle_mute")).toEqual([{ keys: ["discord", "teamspeak"] }]);
  expect(screen.getByText("The console is showing: Main (page 1 of 2)")).toBeInTheDocument();
  expect(screen.getByText("Connected over USB")).toBeInTheDocument();
  await engine.publish((s) => {
    s.connection = null;
    s.attached = false;
    s.status = "No console found over USB or Bluetooth";
  });
  expect(screen.getByText("The console isn't connected. You can still set things up.")).toBeInTheDocument();
  expect(screen.getByText("No console found")).toBeInTheDocument();
});

test("pages: add, show on the console, and the questions they ask", async () => {
  const engine = pretendEngine(fakeSnapshot(), { add_page: 2 });
  render(App);
  await settle();
  await fireEvent.click(screen.getByRole("button", { name: "Add page" }));
  await settle();
  let dialog = screen.getByRole("dialog", { name: "Add page" });
  expect(within(dialog).getByLabelText("Name of the page (shown on the console)")).toHaveValue("Page 3");
  await fireEvent.click(within(dialog).getByRole("button", { name: "OK" }));
  await settle();
  expect(engine.sent("add_page")).toEqual([{ name: "Page 3" }]);

  await fireEvent.click(screen.getByRole("tab", { name: "Streaming" }));
  await fireEvent.click(screen.getByRole("button", { name: "Show this page on the console" }));
  expect(engine.sent("go_to_page")).toEqual([{ page: 1 }]);

  // remove asks first
  await fireEvent.contextMenu(screen.getByRole("tab", { name: "Streaming" }));
  await settle();
  await fireEvent.click(screen.getByRole("menuitem", { name: "Remove" }));
  await settle();
  dialog = screen.getByRole("alertdialog", { name: "Remove page" });
  expect(dialog).toHaveTextContent("Remove the page “Streaming”?");
  await fireEvent.click(within(dialog).getByRole("button", { name: "No" }));
  await settle();
  expect(engine.sent("remove_page")).toEqual([]);

  // and there's always one page
  await engine.publish((s) => s.config.pages.splice(1));
  await fireEvent.contextMenu(screen.getByRole("tab", { name: "Main" }));
  await settle();
  await fireEvent.click(screen.getByRole("menuitem", { name: "Remove" }));
  await settle();
  expect(screen.getByRole("alertdialog", { name: "Remove page" })).toHaveTextContent(
    "There has to be at least one page.",
  );
});

test("the other confirmations use the Python app's words", async () => {
  const engine = pretendEngine();
  render(App);
  await settle();
  await openPage("Collections");
  await fireEvent.click(screen.getByRole("button", { name: "Delete" }));
  await settle();
  let dialog = screen.getByRole("alertdialog", { name: "Delete" });
  expect(dialog).toHaveTextContent("Delete “Games”? Faders set to it will be emptied.");
  await fireEvent.click(within(dialog).getByRole("button", { name: "Yes" }));
  await settle();
  expect(engine.sent("delete_group")).toEqual([{ kind: "collection", id: "games" }]);

  await openPage("Console");
  await fireEvent.change(screen.getByLabelText("Main screen"), { target: { value: "1" } });
  await settle();
  dialog = screen.getByRole("alertdialog", { name: "Main screen" });
  expect(dialog).toHaveTextContent("The console restarts to switch its main screen. Switch now?");
  await fireEvent.click(within(dialog).getByRole("button", { name: "Yes" }));
  await settle();
  expect(engine.sent("change_setting")).toContainEqual({ key: "mainScreen", value: "1" });

  // turning Bluetooth off over Bluetooth
  await engine.publish((s) => (s.connection = { kind: "ble", description: "AA:BB", firmware: "0.3.0" }));
  await fireEvent.click(screen.getByLabelText("Bluetooth link to the PC"));
  await settle();
  dialog = screen.getByRole("alertdialog", { name: "Bluetooth" });
  expect(dialog).toHaveTextContent(
    "You're connected over Bluetooth, so turning it off disconnects this PC until the console is plugged in over USB. Turn it off?",
  );
  await fireEvent.click(within(dialog).getByRole("button", { name: "No" }));
  await settle();
  expect(engine.sent("change_setting").some((c) => c.key === "bluetooth")).toBe(false);
  expect(screen.getByLabelText("Bluetooth link to the PC")).toBeChecked();
});

test("console settings wait for the console", async () => {
  const snap = fakeSnapshot();
  snap.attached = false;
  snap.connection = null;
  pretendEngine(snap);
  render(App);
  await settle();
  await openPage("Console");
  expect(screen.getAllByText("Connect the console to change these.")).toHaveLength(4);
});

test("console settings while the console restarts (the link is let go meanwhile)", async () => {
  const snap = fakeSnapshot();
  snap.attached = false;
  snap.connection = null;
  snap.restarting = true;
  snap.status = "The console is restarting…";
  pretendEngine(snap);
  render(App);
  await settle();
  await openPage("Console");
  expect(screen.getAllByText("The console is restarting…").length).toBeGreaterThanOrEqual(2);
  expect(screen.queryByText("Connect the console to change these.")).toBeNull();
});

test("apps: rename, colour, keep off, add and forget", async () => {
  const engine = pretendEngine(fakeSnapshot(), { add_program: "game.exe" });
  render(App);
  await settle();
  await openPage("Apps");
  const name = screen.getByLabelText("Name of Spotify on the console");
  expect(name).toHaveAttribute("placeholder", "Spotify");
  await fireEvent.change(name, { target: { value: "Music" } });
  expect(engine.sent("set_app_name")).toEqual([{ key: "spotify", name: "Music" }]);
  await fireEvent.click(screen.getByLabelText("Keep System sounds off “any app” faders"));
  expect(engine.sent("set_hidden")).toEqual([{ key: "system", hidden: true }]);
  await fireEvent.click(screen.getByRole("button", { name: "Clear Colour of Valorant" }));
  expect(engine.sent("set_app_color")).toEqual([{ key: "valorant", color: "" }]);
  // "Now": live volume, muted, or blank
  const row = (text: string) => screen.getByText(text, { selector: ".appname" }).closest("tr")!;
  expect(within(row("Steam")).getByText("40%")).toBeInTheDocument();
  expect(within(row("Discord")).getByText("muted")).toBeInTheDocument();
  expect(row("Firefox").querySelector(".now")).toHaveTextContent("");

  await fireEvent.click(row("Firefox"));
  await fireEvent.click(row("OBS"), { ctrlKey: true });
  await fireEvent.click(screen.getByRole("button", { name: "Forget selected" }));
  await settle();
  expect(engine.sent("forget_apps")).toEqual([{ keys: ["firefox", "obs"] }]);

  await fireEvent.click(screen.getByRole("button", { name: "Add program…" }));
  await settle();
  const dialog = screen.getByRole("dialog", { name: "Add a program" });
  await fireEvent.input(within(dialog).getByLabelText("The program's name, e.g. spotify or firefox"), {
    target: { value: " Game " },
  });
  await fireEvent.click(within(dialog).getByRole("button", { name: "OK" }));
  await settle();
  expect(engine.sent("add_program")).toEqual([{ name: "game" }]);
});

test("updates: check and install", async () => {
  const snap = fakeSnapshot();
  snap.update = { available: true, version: "0.5.0", busy: false, message: "", can_install: true };
  const engine = pretendEngine(snap);
  render(App);
  await settle();
  expect(screen.getByRole("button", { name: "Updates (an update is available)" })).toBeInTheDocument();
  await openPage("Updates (an update is available)");
  expect(screen.getByText("Fader Console 1.2.3")).toBeInTheDocument();
  expect(screen.getByText("Version 0.5.0 is out.")).toBeInTheDocument();
  await fireEvent.click(screen.getByRole("button", { name: "Update to 0.5.0" }));
  expect(engine.sent("install_update")).toHaveLength(1);
  await engine.publish((s) => {
    s.update = { available: true, version: "0.5.0", busy: true, message: "Downloading update… 42%", can_install: true };
  });
  expect(screen.getByText("Downloading update… 42%")).toBeInTheDocument();
  await engine.publish((s) => {
    s.update = { available: true, version: "0.5.0", busy: false, message: "", can_install: false };
  });
  expect(screen.getByRole("button", { name: "Open the release page" })).toBeInTheDocument();
});

test("updates: check now says Checking… until the engine answers, then the result", async () => {
  const snap = fakeSnapshot();
  snap.update = { available: false, version: null, busy: false, message: "", can_install: true };
  let answer: (v: unknown) => void = () => {};
  const engine = pretendEngine(snap, { check_updates: () => new Promise((r) => (answer = r)) });
  render(App);
  await settle();
  await openPage("Updates");
  expect(screen.getByRole("status")).toHaveTextContent("");
  await fireEvent.click(screen.getByRole("button", { name: "Check now" }));
  await settle();
  expect(engine.sent("check_updates")).toHaveLength(1);
  expect(screen.getByRole("status")).toHaveTextContent("Checking…");
  expect(screen.getByRole("button", { name: "Check now" })).toBeDisabled();
  await engine.publish((s) => {
    s.update = { available: false, version: "1.2.3", busy: false, message: "", can_install: true };
  });
  answer(null);
  await settle();
  expect(screen.getByRole("status")).toHaveTextContent("You have the latest version.");
  // an error from the check stays on show
  await engine.publish((s) => {
    s.update.message = "Could not check for updates: GitHub said 500";
  });
  expect(screen.getByRole("status")).toHaveTextContent("Could not check for updates: GitHub said 500");
});
