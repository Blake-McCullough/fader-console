import { render, screen } from "@testing-library/svelte";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, expect, test } from "vitest";
import App from "./App.svelte";

afterEach(() => clearMocks());

test("shows the app name and the version from the engine", async () => {
  mockIPC((cmd) => (cmd === "app_version" ? "1.2.3-dev+abcdef0" : undefined));
  render(App);
  expect(screen.getByRole("heading", { name: "Fader Console" })).toBeInTheDocument();
  expect(await screen.findByText("Version 1.2.3-dev+abcdef0")).toBeInTheDocument();
});
