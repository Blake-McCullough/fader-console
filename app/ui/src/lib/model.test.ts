import { expect, test } from "vitest";
import { fakeSnapshot } from "../dev/fakeState";
import { connectionChip, fallbackColor, kindChip, levelText, normaliseProgram, pct, usedOn, whereLine } from "./model";
import { sha1Hex } from "./sha1";

test("SHA-1 and the fallback colours match the engine's", () => {
  expect(sha1Hex("")).toBe("da39a3ee5e6b4b0d3255bfef95601890afd80709");
  expect(sha1Hex("abc")).toBe("a9993e364706816aba3e25717850c26c9cd0d89d");
  // icon ids (the first 8 hex digits) and colours as Python's hashlib / the engine make them
  expect(sha1Hex("spotify.exe").slice(0, 8)).toBe("d560db69");
  expect(sha1Hex("Música").slice(0, 8)).toBe("578afe0c");
  expect(fallbackColor("spotify.exe")).toBe("FF8A3D");
  expect(fallbackColor("discord")).toBe("4CD964");
  expect(fallbackColor("Música")).toBe("FFD23D");
});

test("volumes round like Python", () => {
  expect(pct(0.305)).toBe(30);
  expect(pct(0.125)).toBe(12);
  expect(pct(0.8)).toBe(80);
  expect(pct(1.4)).toBe(100);
});

test("words on the faders page", () => {
  const s = fakeSnapshot();
  expect(whereLine(s)).toBe("The console is showing: Main (page 1 of 2)");
  s.pages.push({ name: "More apps", extra: true, faders: [] });
  expect(whereLine(s)).toBe("The console is showing: Main (page 1 of 3) · 1 extra page of other apps");
  s.pages.push({ name: "More apps", extra: true, faders: [] });
  s.attached = false;
  expect(whereLine(s)).toBe("The console isn't connected. You can still set things up. · 2 extra pages of other apps");
  expect(kindChip(s.config, { type: "collection", id: "games" }, null)).toBe("GAMES");
  s.config.collections[0].name = "Shooters and racers";
  expect(kindChip(s.config, { type: "collection", id: "games" }, null)).toBe("SHOOTERS A");
  expect(kindChip(s.config, { type: "empty" }, null)).toBe("—");
  expect(levelText(s.pages[1].faders[0].fader)).toBe("not running");
  expect(usedOn(s.config, "joined", "j1a2b3c")).toBe("On Main → fader 3");
  expect(usedOn(s.config, "joined", "nope")).toBe("Not on a fader yet: choose it under Faders → Change…");
});

test("connection chip", () => {
  const s = fakeSnapshot();
  expect(connectionChip(s)).toMatchObject({ tone: "ok", text: "Connected over USB", title: "USB (/dev/ttyACM0) · firmware 0.3.0" });
  s.mode = "home";
  expect(connectionChip(s)).toMatchObject({ tone: "home", text: "Console is in smart home mode" });
  s.restarting = true;
  expect(connectionChip(s)).toMatchObject({ tone: "warn", text: "The console is restarting…" });
  // the app lets go of a restarting console until it's back: still "restarting"
  s.connection = null;
  s.status = "The console is restarting…";
  expect(connectionChip(s)).toMatchObject({ tone: "warn", text: "The console is restarting…" });
  s.restarting = false;
  s.status = "Console disconnected, looking again…";
  expect(connectionChip(s)).toMatchObject({ tone: "warn", text: "Looking for the console…" });
  s.status = "Bluetooth unavailable: no adapter";
  expect(connectionChip(s)).toMatchObject({ tone: "off", text: "No console found", title: "Bluetooth unavailable: no adapter" });
});

test("program names like the engine's", () => {
  expect(normaliseProgram(" Valorant ", "windows")).toBe("valorant.exe");
  expect(normaliseProgram("game.EXE", "windows")).toBe("game.exe");
  expect(normaliseProgram("Spotify", "linux")).toBe("spotify");
});
