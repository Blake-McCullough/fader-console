import { invoke } from "@tauri-apps/api/core";

/** The app's version as baked in at build time (x.y.z, or x.y.z-dev+sha). */
export function appVersion(): Promise<string> {
  return invoke<string>("app_version");
}
