// Runs the windows in a plain browser against a made-up engine (npm run dev, then open
// /mock.html, /mock.html?view=flyout or /mock.html?view=overlay&volume=42&muted). Not part of
// the app's build.
import { emit } from "@tauri-apps/api/event";
import { mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import { FAKE_COVER, fakeSnapshot } from "./fakeState";

const snap = fakeSnapshot();
const params = new URLSearchParams(location.search);
if (params.get("update")) snap.update = { available: true, version: "0.5.0", busy: false, message: "", can_install: true };

mockConvertFileSrc("windows");
const internals = (window as unknown as { __TAURI_INTERNALS__: { convertFileSrc: (p: string, s?: string) => string } })
  .__TAURI_INTERNALS__;
const plain = internals.convertFileSrc;
internals.convertFileSrc = (path: string, scheme = "asset") => (scheme === "cover" ? FAKE_COVER : plain(path, scheme));

const publish = () => setTimeout(() => emit("state", structuredClone(snap)), 0);

mockIPC(
  (cmd, args) => {
    const a = (args ?? {}) as Record<string, unknown>;
    switch (cmd) {
      case "get_state":
        return structuredClone(snap);
      case "app_version":
        return "0.4.2";
      case "go_to_page":
        snap.page = Number(a.page);
        publish();
        return null;
      case "set_master":
        if (snap.master) snap.master.volume = Number(a.value) / 100;
        publish();
        return null;
      case "set_from_window": {
        const fader = snap.pages[Number(a.page)]?.faders[Number(a.fader)]?.fader;
        if (fader) fader.volume = Number(a.value) / 100;
        publish();
        return null;
      }
      case "toggle_mute": {
        const keys = a.keys as string[];
        for (const p of snap.pages) for (const v of p.faders) if (v.fader && v.fader.keys.join() === keys.join()) v.fader.muted = !v.fader.muted;
        if (keys.join() === "master" && snap.master) snap.master.muted = !snap.master.muted;
        publish();
        return null;
      }
      case "last_overlay":
        return {
          name: params.get("name") ?? "Spotify",
          icon_key: params.get("key") ?? "spotify",
          has_icon: false,
          color: params.get("color") ?? "1ED760",
          volume: Number(params.get("volume") ?? 42),
          muted: params.has("muted"),
        };
      default:
        return null;
    }
  },
  { shouldMockEvents: true },
);
