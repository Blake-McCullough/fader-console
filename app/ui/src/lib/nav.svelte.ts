// Which page of the main window is open, and which group the group pages have selected.
export type PageId = "faders" | "collections" | "joined" | "apps" | "console" | "updates";

const PAGES: PageId[] = ["faders", "collections", "joined", "apps", "console", "updates"];

/** The page a window address asks for (`?page=updates`, when the tray's "Update to…" opens the
 * window the first time), else the Faders page. */
export function pageFromSearch(search: string): PageId {
  const page = new URLSearchParams(search).get("page");
  return PAGES.find((p) => p === page) ?? "faders";
}

export const nav = $state<{ page: PageId; group: { collection: string | null; joined: string | null } }>({
  page: pageFromSearch(typeof window === "undefined" ? "" : window.location.search),
  group: { collection: null, joined: null },
});

/** Opens a group on its page (after "New joined group…" / "New collection…"). */
export function showGroup(kind: "collection" | "joined", id: string) {
  nav.group[kind] = id;
  nav.page = kind === "collection" ? "collections" : "joined";
}
