// Entries of the pop-up menus (the Change menu, Add app, the page pills' Rename / Remove).
export interface MenuIcon {
  key: string | null;
  name: string;
  color?: string;
}

export type MenuEntry =
  | { kind: "item"; label: string; icon?: MenuIcon; disabled?: boolean; onselect: () => void }
  | { kind: "sub"; label: string; items: MenuEntry[] }
  | { kind: "heading"; label: string }
  | { kind: "sep" };

export const item = (label: string, onselect: () => void, icon?: MenuIcon): MenuEntry => ({
  kind: "item",
  label,
  onselect,
  icon,
});
export const sub = (label: string, items: MenuEntry[]): MenuEntry => ({ kind: "sub", label, items });
export const heading = (label: string): MenuEntry => ({ kind: "heading", label });
export const sep: MenuEntry = { kind: "sep" };

/** Where a menu opens: under a button, or at the pointer. */
export interface Anchor {
  left: number;
  top: number;
  /** the left edge to open towards when there's no room on the right (a submenu's parent) */
  right?: number;
  bottom?: number;
}
