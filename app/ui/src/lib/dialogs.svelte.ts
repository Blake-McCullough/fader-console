// Questions the windows ask (a name, "are you sure?"), shown by <DialogHost>.
export type Dialog =
  | { kind: "ask"; title: string; text: string; value: string; resolve: (v: string | null) => void }
  | { kind: "confirm"; title: string; text: string; resolve: (v: boolean) => void }
  | { kind: "inform"; title: string; text: string; resolve: () => void };

export const dialogs = $state<{ current: Dialog | null }>({ current: null });

/** Asks for some text; null when cancelled. */
export function ask(title: string, text: string, value = ""): Promise<string | null> {
  return new Promise((resolve) => {
    dialogs.current = { kind: "ask", title, text, value, resolve };
  });
}

/** Asks Yes or No. */
export function confirm(title: string, text: string): Promise<boolean> {
  return new Promise((resolve) => {
    dialogs.current = { kind: "confirm", title, text, resolve };
  });
}

/** Says something, with an OK button. */
export function inform(title: string, text: string): Promise<void> {
  return new Promise((resolve) => {
    dialogs.current = { kind: "inform", title, text, resolve };
  });
}
