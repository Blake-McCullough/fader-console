// How the windows move a level the engine changed: the console's faders send ~25 changes a
// second in 1 % steps and the windows hear about them up to 10 times a second, so drawn as
// they come they jump. A spring (about critically damped: no overshoot) glides between them,
// settling in about 0.2 s.
import { Spring } from "svelte/motion";

export const GLIDE = { stiffness: 0.15, damping: 0.8, precision: 0.05 };

/** A level (0-100) that glides to each new value. */
export function glide(start: number): Spring<number> {
  return new Spring(clamp(start), GLIDE);
}

export function clamp(v: number): number {
  return Math.max(0, Math.min(100, Number.isFinite(v) ? v : 0));
}
