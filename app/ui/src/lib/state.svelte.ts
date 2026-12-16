// The engine's latest snapshot and screen previews, kept up to date from its events.
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import type { ScreenFrame, ScreensEvent, Snapshot } from "./types";

export const live = $state<{ snap: Snapshot | null; screens: Record<string, ScreenFrame> }>({
  snap: null,
  screens: {},
});

/** Starts following the engine; returns a function that stops it. */
export async function follow(): Promise<() => void> {
  let fromEvent = false;
  const stopState = await listen<Snapshot>("state", (e) => {
    fromEvent = true;
    live.snap = e.payload;
  });
  const stopScreens = await listen<ScreensEvent>("screens", (e) => {
    live.screens = e.payload.screens ?? {};
  });
  try {
    const snap = await api.getState();
    if (!fromEvent && snap) live.snap = snap;
  } catch (e) {
    console.error("can't read the app's state", e);
  }
  return () => {
    // the window is going away anyway: nothing to do if this fails
    for (const stop of [stopState, stopScreens]) Promise.resolve().then(stop).catch(() => {});
  };
}
