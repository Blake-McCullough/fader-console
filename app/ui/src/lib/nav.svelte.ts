// Which page of the main window is open, and which group the group pages have selected.
export type PageId = "faders" | "collections" | "joined" | "apps" | "console" | "updates";

export const nav = $state<{ page: PageId; group: { collection: string | null; joined: string | null } }>({
  page: "faders",
  group: { collection: null, joined: null },
});

/** Opens a group on its page (after "New joined group…" / "New collection…"). */
export function showGroup(kind: "collection" | "joined", id: string) {
  nav.group[kind] = id;
  nav.page = kind === "collection" ? "collections" : "joined";
}
