// What the windows ask the engine (Tauri commands, see gui.rs) and where they get pictures.
// The windows never change settings themselves: every change is a command, and the engine
// sends back a new snapshot.
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { Overlay, Slot, Snapshot } from "./types";

/** The app's version as baked in at build time (x.y.z, or x.y.z-dev+sha). */
export function appVersion(): Promise<string> {
  return invoke<string>("app_version");
}

/**
 * Where the window gets an app's icon (a PNG, up to 128x128, see-through around the icon): the
 * app's `icon://` address, spelled the way this system's web view wants it. Not found until the
 * app's icon is known.
 */
export function iconUrl(key: string): string {
  return convertFileSrc(key, "icon");
}

/** Where the window gets a song cover (a PNG) from the `cover://` scheme. */
export function coverUrl(key: string): string {
  return convertFileSrc(key, "cover");
}

export type GroupKind = "joined" | "collection";

export const api = {
  getState: () => invoke<Snapshot>("get_state"),
  setSlot: (page: number, fader: number, slot: Slot) => invoke("set_slot", { page, fader, slot }),
  addPage: (name: string) => invoke<number>("add_page", { name }),
  renamePage: (page: number, name: string) => invoke("rename_page", { page, name }),
  removePage: (page: number) => invoke("remove_page", { page }),
  movePage: (from: number, to: number) => invoke("move_page", { from, to }),
  goToPage: (page: number) => invoke("go_to_page", { page }),
  setFromWindow: (page: number, fader: number, value: number) =>
    invoke("set_from_window", { page, fader, value }),
  setMaster: (value: number) => invoke("set_master", { value }),
  toggleMute: (keys: string[]) => invoke("toggle_mute", { keys }),
  setConfig: (key: string, value: unknown) => invoke("set_config", { key, value }),
  createGroup: (kind: GroupKind, name: string) => invoke<string>("create_group", { kind, name }),
  updateGroup: (kind: GroupKind, id: string, changes: Record<string, unknown>) =>
    invoke("update_group", { kind, id, changes }),
  deleteGroup: (kind: GroupKind, id: string) => invoke("delete_group", { kind, id }),
  setAppName: (key: string, name: string) => invoke("set_app_name", { key, name }),
  setAppColor: (key: string, color: string) => invoke("set_app_color", { key, color }),
  setHidden: (key: string, hidden: boolean) => invoke("set_hidden", { key, hidden }),
  addProgram: (name: string) => invoke<string>("add_program", { name }),
  forgetApps: (keys: string[]) => invoke("forget_apps", { keys }),
  changeSetting: (key: string, value: string | number | boolean) =>
    invoke("change_setting", { key, value }),
  reloadConsoleSettings: () => invoke("reload_console_settings"),
  checkConsoleUpdates: () => invoke("check_console_updates"),
  updateConsole: () => invoke("update_console"),
  lastOverlay: () => invoke<Overlay | null>("last_overlay"),
  setPreview: (on: boolean) => invoke("set_preview", { on }),
  wantIcons: (keys: string[]) => invoke("want_icons", { keys }),
  reconnect: () => invoke("reconnect"),
  forgetBle: () => invoke("forget_ble"),
  setAutostart: (on: boolean) => invoke("set_autostart", { on }),
  checkUpdates: () => invoke("check_updates"),
  installUpdate: () => invoke("install_update"),
  openWindow: () => invoke("open_window"),
  /** The page the main window has open, so a window made again opens on it. */
  windowPage: (page: string) => invoke("window_page", { page }),
  openFlyout: () => invoke("open_flyout"),
  closeFlyout: () => invoke("close_flyout"),
  fitFlyout: (height: number) => invoke("fit_flyout", { height }),
  quit: () => invoke("quit"),
};
