import { expect, test } from "vitest";
import { pageFromSearch } from "./nav.svelte";

test("a window made for the tray's Update entry opens on the Updates page", () => {
  expect(pageFromSearch("?page=updates")).toBe("updates");
  expect(pageFromSearch("?page=console")).toBe("console");
  // anything else: the Faders page
  expect(pageFromSearch("")).toBe("faders");
  expect(pageFromSearch("?view=flyout")).toBe("faders");
  expect(pageFromSearch("?page=nonsense")).toBe("faders");
});
