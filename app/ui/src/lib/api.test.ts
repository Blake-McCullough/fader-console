import { clearMocks, mockConvertFileSrc } from "@tauri-apps/api/mocks";
import { afterEach, expect, test } from "vitest";
import { iconUrl } from "./api";

afterEach(() => clearMocks());

test("icon addresses use the icon scheme on Linux and Windows", () => {
  mockConvertFileSrc("linux");
  expect(iconUrl("spotify")).toBe("icon://localhost/spotify");
  expect(iconUrl("alsa plug-in [mpv]")).toBe("icon://localhost/alsa%20plug-in%20%5Bmpv%5D");
  mockConvertFileSrc("windows");
  expect(iconUrl("spotify.exe")).toBe("http://icon.localhost/spotify.exe");
});
