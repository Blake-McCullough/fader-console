// A pretend engine for the front-end tests: records every command and can publish snapshots
// and screen previews like the real one.
import { emit } from "@tauri-apps/api/event";
import { mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import { act } from "@testing-library/svelte";
import { fakeSnapshot } from "../dev/fakeState";
import type { ScreenFrame, Snapshot } from "../lib/types";

export interface Call {
  cmd: string;
  args: Record<string, unknown>;
}

export function pretendEngine(snap: Snapshot = fakeSnapshot(), answers: Record<string, unknown> = {}) {
  const calls: Call[] = [];
  let state = snap;
  mockConvertFileSrc("linux");
  mockIPC(
    (cmd, args) => {
      calls.push({ cmd, args: (args ?? {}) as Record<string, unknown> });
      if (cmd === "get_state") return structuredClone(state);
      if (cmd === "app_version") return "1.2.3";
      if (cmd in answers) {
        const a = answers[cmd];
        return typeof a === "function" ? a(args) : a;
      }
      return null;
    },
    { shouldMockEvents: true },
  );
  return {
    calls,
    get state() {
      return state;
    },
    /** The commands sent with this name (not counting the ones every window sends). */
    sent(cmd: string) {
      return calls.filter((c) => c.cmd === cmd).map((c) => c.args);
    },
    /** Publishes a new snapshot (the `state` event). */
    async publish(change: (s: Snapshot) => void = () => {}) {
      state = structuredClone(state);
      change(state);
      await act(() => emit("state", structuredClone(state)));
    },
    async screens(screens: Record<string, ScreenFrame>) {
      await act(() => emit("screens", { screens }));
    },
  };
}

/** Lets promises and Svelte updates settle. */
export async function settle() {
  for (let i = 0; i < 5; i++) await act(() => new Promise((r) => setTimeout(r, 0)));
}
