// The tray flyout against a pretend engine.
import { clearMocks } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, test } from "vitest";
import Flyout from "../Flyout.svelte";
import { fakeSnapshot } from "../dev/fakeState";
import { live } from "../lib/state.svelte";
import { pretendEngine, settle } from "./engine";

beforeEach(() => {
  live.snap = null;
  live.screens = {};
});
afterEach(() => {
  cleanup();
  clearMocks();
});

function rows() {
  return within(screen.getByRole("list", { name: "Faders on the console's page" })).getAllByRole("listitem");
}

test("shows the faders of the console's page and the master", async () => {
  const engine = pretendEngine();
  render(Flyout);
  await settle();
  expect(screen.getByRole("heading", { name: "Fader Console" })).toBeInTheDocument();
  expect(screen.getByText("USB · page 1 of 2")).toBeInTheDocument();
  const r = rows();
  expect(r).toHaveLength(4);
  expect(r.map((li) => li.querySelector(".name")?.textContent)).toEqual(["Spotify", "Valorant", "Discord", "Chrome"]);
  expect(within(r[0]).getByText("One app")).toBeInTheDocument();
  expect(within(r[1]).getByText("Games")).toBeInTheDocument();
  expect(within(r[2]).getByText("Discord + TeamSpeak")).toBeInTheDocument();
  expect(within(r[2]).getByText("Muted")).toBeInTheDocument();
  expect(within(r[3]).getByText("70%")).toBeInTheDocument();

  // volume and mute work like the main window's
  await fireEvent.keyDown(within(r[3]).getByRole("slider"), { key: "ArrowLeft" });
  expect(engine.sent("set_from_window")).toEqual([{ page: 0, fader: 3, value: 69 }]);
  await fireEvent.click(within(r[2]).getByRole("button", { name: "Unmute Discord" }));
  expect(engine.sent("toggle_mute")).toEqual([{ keys: ["discord", "teamspeak"] }]);
  const master = screen.getByRole("slider", { name: "Master volume" });
  expect(master).toHaveValue("60");
  await fireEvent.keyDown(master, { key: "PageDown" });
  expect(engine.sent("set_master")).toEqual([{ value: 50 }]);
  await fireEvent.click(screen.getByRole("button", { name: "Mute the master volume" }));
  expect(engine.sent("toggle_mute").slice(-1)[0]).toEqual({ keys: ["master"] });

  // the flyout never asks for previews
  expect(engine.sent("set_preview")).toEqual([]);
});

test("the page switcher changes the console's page", async () => {
  const engine = pretendEngine();
  render(Flyout);
  await settle();
  const tabs = within(screen.getByRole("tablist", { name: "The console's page" })).getAllByRole("tab");
  expect(tabs.map((t) => t.textContent)).toEqual(["Main", "Streaming"]);
  expect(tabs[0]).toHaveAttribute("aria-selected", "true");
  await fireEvent.click(tabs[1]);
  expect(engine.sent("go_to_page")).toEqual([{ page: 1 }]);
  await engine.publish((s) => (s.page = 1));
  expect(rows()[0]).toHaveTextContent("OBS");
  expect(rows()[0]).toHaveTextContent("not running");
  expect(within(rows()[0]).getByRole("slider")).toBeDisabled();

  // more than 3 pages: arrows
  await engine.publish((s) => {
    for (const name of ["More apps", "More apps"]) s.pages.push({ name, extra: true, faders: [] });
  });
  expect(screen.queryByRole("tablist")).not.toBeInTheDocument();
  await fireEvent.click(screen.getByRole("button", { name: "Next page" }));
  expect(engine.sent("go_to_page").slice(-1)[0]).toEqual({ page: 2 });
  await fireEvent.click(screen.getByRole("button", { name: "Previous page" }));
  expect(engine.sent("go_to_page").slice(-1)[0]).toEqual({ page: 0 });
});

test("also playing: running apps that aren't on this page", async () => {
  const engine = pretendEngine();
  render(Flyout);
  await settle();
  const also = screen.getByRole("region", { name: "ALSO PLAYING · ON PAGE 2" });
  const items = within(also).getAllByRole("listitem");
  expect(items.map((i) => i.textContent?.replace(/\s+/g, " ").trim())).toEqual(["S Steam 40%", "S System sounds 100%"]);
  // hidden apps are left out; with none left the section goes
  await engine.publish((s) => (s.config.hidden = ["steam", "system"]));
  expect(screen.queryByRole("region", { name: /ALSO PLAYING/ })).not.toBeInTheDocument();
  await engine.publish((s) => {
    s.config.hidden = [];
    s.pages[1].faders[1].fader = null;
  });
  expect(screen.getByRole("region", { name: "ALSO PLAYING" })).toBeInTheDocument();
});

test("buttons open the main window; Esc closes the flyout", async () => {
  const engine = pretendEngine();
  render(Flyout);
  await settle();
  await fireEvent.click(screen.getByRole("button", { name: "Open the full window" }));
  await fireEvent.click(screen.getByRole("button", { name: "Open Fader Console" }));
  expect(engine.sent("open_window")).toHaveLength(2);
  await fireEvent.keyDown(window, { key: "Escape" });
  await settle();
  expect(engine.sent("close_flyout")).toHaveLength(1);
});

test("the status line follows the connection", async () => {
  const snap = fakeSnapshot();
  snap.connection = null;
  snap.attached = false;
  snap.status = "Looking for the console…";
  const engine = pretendEngine(snap);
  render(Flyout);
  await settle();
  expect(screen.getByText("Looking for the console…")).toBeInTheDocument();
  await engine.publish((s) => (s.status = "No console found over USB or Bluetooth"));
  expect(screen.getByText("No console found")).toBeInTheDocument();
  await engine.publish((s) => {
    s.connection = { kind: "ble", description: "AA:BB:CC:DD:EE:FF", firmware: "0.3.0" };
    s.attached = true;
  });
  expect(screen.getByText("Bluetooth · page 1 of 2")).toBeInTheDocument();
});
