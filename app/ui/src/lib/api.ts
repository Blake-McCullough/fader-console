import { convertFileSrc, invoke } from "@tauri-apps/api/core";

/** The app's version as baked in at build time (x.y.z, or x.y.z-dev+sha). */
export function appVersion(): Promise<string> {
  return invoke<string>("app_version");
}

/**
 * Where the window gets an app's icon (a PNG, up to 64x64): the app's `icon://` address,
 * spelled the way this system's web view wants it. Not found until the app's icon is known.
 */
export function iconUrl(key: string): string {
  return convertFileSrc(key, "icon");
}
