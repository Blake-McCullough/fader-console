// The volume overlay against a pretend engine.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { act, cleanup, render, screen } from "@testing-library/svelte";
import { afterEach, expect, test } from "vitest";
import Overlay from "../Overlay.svelte";
import type { Overlay as Shown } from "../lib/types";
import { pretendEngine, settle } from "./engine";

afterEach(() => {
  cleanup();
  clearMocks();
});

const spotify: Shown = {
  name: "Spotify",
  icon_key: "spotify",
  has_icon: true,
  color: "1ED760",
  volume: 42,
  muted: false,
};

test("shows what the console changed, and fades out", async () => {
  pretendEngine(undefined, { last_overlay: null });
  render(Overlay);
  await settle();
  expect(screen.queryByRole("status")).not.toBeInTheDocument();

  await act(() => emit("overlay", spotify));
  const box = screen.getByRole("status");
  expect(box).toHaveClass("shown");
  expect(screen.getByText("Spotify")).toBeInTheDocument();
  expect(screen.getByText("42%")).toBeInTheDocument();
  expect(box.querySelector("img")).toHaveAttribute("src", expect.stringContaining("spotify"));

  // muted, and an app without an icon: a letter in its colour
  await act(() => emit("overlay", { ...spotify, name: "Discord", icon_key: "discord", has_icon: false, muted: true }));
  expect(screen.getByText("Muted")).toBeInTheDocument();
  expect(box.querySelector("img")).toBeNull();
  expect(screen.getByText("D")).toBeInTheDocument();

  // gone a moment after the last change
  await new Promise((r) => setTimeout(r, 1300));
  await settle();
  expect(box).not.toHaveClass("shown");
});

test("the level glides while the same app keeps changing, and jumps to another app", async () => {
  pretendEngine(undefined, { last_overlay: null });
  render(Overlay);
  await settle();
  await act(() => emit("overlay", spotify));
  expect(screen.getByText("42%")).toBeInTheDocument();
  await act(() => emit("overlay", { ...spotify, volume: 80 }));
  // on its way, not there at once
  expect(screen.queryByText("80%")).not.toBeInTheDocument();
  await new Promise((r) => setTimeout(r, 500));
  await settle();
  expect(screen.getByText("80%")).toBeInTheDocument();
  // another app: its own level straight away
  await act(() => emit("overlay", { ...spotify, name: "Discord", icon_key: "discord", volume: 10 }));
  expect(screen.getByText("10%")).toBeInTheDocument();
});

test("a window just made shows the change that made it", async () => {
  pretendEngine(undefined, { last_overlay: { ...spotify, name: "Master volume", icon_key: "master", volume: 70 } });
  render(Overlay);
  await settle();
  expect(screen.getByText("Master volume")).toBeInTheDocument();
  expect(screen.getByText("70%")).toBeInTheDocument();
  expect(screen.getByRole("status")).toHaveClass("shown");
});
