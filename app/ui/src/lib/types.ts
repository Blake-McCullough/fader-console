// The engine's snapshot (the `state` event) and the `screens` event, as the Rust side
// serialises them (controller.rs `Snapshot`, engine.rs `Screens`).

export type SlotType = "master" | "app" | "joined" | "collection" | "auto" | "empty";

/** One fader of a page as the settings store it. */
export interface Slot {
  type?: SlotType | string;
  app?: string;
  id?: string;
  [extra: string]: unknown;
}

export interface ConfigPage {
  name: string;
  faders: Slot[];
}

export interface Group {
  id: string;
  name: string;
  apps: string[];
  color: string;
  folders?: string[];
}

export interface KnownApp {
  name?: string;
  path?: string;
  icon?: string;
  [extra: string]: unknown;
}

export interface Config {
  transport: "auto" | "usb" | "ble" | string;
  use_bluetooth: boolean;
  serial_port: string;
  ble_address: string;
  pages: ConfigPage[];
  extra_pages: boolean;
  joined: Group[];
  collections: Group[];
  hidden: string[];
  names: Record<string, string>;
  colors: Record<string, string>;
  known_apps: Record<string, KnownApp>;
  buttons: Record<string, string>;
  knob: "master" | "pages" | string;
  knob_step: number;
  show_screens: boolean;
  /** The Faders page shows the console's screens as they are, not drawn by the window. */
  live_screens: boolean;
  poll_interval: number;
  check_updates: boolean;
  show_covers: boolean;
  volume_overlay: boolean;
}

/** What the volume overlay shows: the console just changed this. */
export interface Overlay {
  name: string;
  /** The app whose icon it shows, or "master". */
  icon_key: string | null;
  has_icon: boolean;
  /** "RRGGBB" */
  color: string;
  volume: number;
  muted: boolean;
}

/** What a fader controls right now. */
export interface FaderState {
  type: SlotType | string;
  label: string;
  name: string;
  keys: string[];
  icon_key: string | null;
  volume: number;
  muted: boolean;
  note: string;
  /** "RRGGBB" */
  color: string;
  chosen_color: string;
  idle: boolean;
  group_id: string;
  /** The song cover's key for `cover://`, when there is one. */
  cover: string | null;
}

export interface FaderView {
  slot: Slot | null;
  fader: FaderState | null;
}

export interface PageView {
  name: string;
  extra: boolean;
  faders: FaderView[];
}

export interface SessionView {
  key: string;
  name: string;
  volume: number;
  muted: boolean;
}

export interface Connection {
  kind: "usb" | "ble" | string;
  description: string;
  firmware: string | null;
}

/** A console firmware update from the app. */
export interface ConsoleUpdate {
  version: string;
  stage: "downloading" | "sending" | "done" | "failed" | string;
  progress: number;
  message: string;
}

export interface UpdateState {
  available: boolean;
  version: string | null;
  busy: boolean;
  message: string;
  can_install: boolean;
}

export interface Area {
  id: string;
  hidden: boolean;
  name: string;
}

export interface Snapshot {
  status: string;
  connection: Connection | null;
  mode: string;
  attached: boolean;
  console_version: string | null;
  pages: PageView[];
  page: number;
  sessions: SessionView[];
  master: SessionView | null;
  console_settings: Record<string, string>;
  console_info: Record<string, string>;
  settings_loaded: boolean;
  areas: Area[];
  restarting: boolean;
  update: UpdateState;
  console_update: ConsoleUpdate | null;
  /** The newest release when it's newer than the console's firmware. */
  console_latest: string | null;
  audio_backend: string;
  config: Config;
  platform: "windows" | "linux" | string;
  icons: string[];
  collections_running: Record<string, string>;
  autostart: boolean | null;
}

/** One console screen: RGB565 little-endian pixels, base64. */
export interface ScreenFrame {
  width: number;
  height: number;
  data: string;
}

export interface ScreensEvent {
  screens: Record<string, ScreenFrame>;
}
