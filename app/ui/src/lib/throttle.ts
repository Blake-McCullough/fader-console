/**
 * Calls `fn` at most once per `ms` while values keep coming, and always with the last value.
 * Dragging a fader sends ~25 updates a second this way, and the final position is never lost.
 */
export function throttle<T>(fn: (value: T) => void, ms: number) {
  let last = 0;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let pending: { value: T } | null = null;
  const fire = () => {
    timer = null;
    if (pending) {
      const { value } = pending;
      pending = null;
      last = Date.now();
      fn(value);
    }
  };
  return {
    push(value: T) {
      pending = { value };
      const wait = last + ms - Date.now();
      if (wait <= 0 && !timer) fire();
      else if (!timer) timer = setTimeout(fire, Math.max(0, wait));
    },
    /** Sends the last value now (e.g. when the drag ends). */
    flush() {
      if (timer) clearTimeout(timer);
      timer = null;
      fire();
    },
  };
}

/** Calls `fn` once values stop coming for `ms`. */
export function debounce<T>(fn: (value: T) => void, ms: number) {
  let timer: ReturnType<typeof setTimeout> | null = null;
  return {
    push(value: T) {
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        fn(value);
      }, ms);
    },
    get active() {
      return timer !== null;
    },
  };
}
