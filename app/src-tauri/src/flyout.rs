//! Where the tray flyout goes. Windows: above the tray icon, right-aligned to it, inside the
//! work area (below it when the taskbar is at the top). Linux, where most trays don't say
//! where they are: the top-right corner of the screen. All in physical pixels.

/// The flyout is at most this big (logical pixels); it shrinks to what's in it.
pub const WIDTH: f64 = 400.0;
pub const MAX_HEIGHT: f64 = 680.0;
/// Gap to the tray icon and the screen edges (logical pixels).
pub const GAP: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The flyout's top-left corner for a flyout of `size` (w, h) in `work` (the monitor's work
/// area), next to `anchor` (the tray icon) when known. `gap` is in the same pixels.
pub fn place(anchor: Option<Rect>, work: Rect, size: (f64, f64), gap: f64) -> (f64, f64) {
    let (w, h) = size;
    let (x, y) = match anchor {
        Some(a) => {
            let x = a.x + a.w - w;
            let above = a.y - h - gap;
            // taskbar at the top: open under the icon
            let y = if above < work.y {
                a.y + a.h + gap
            } else {
                above
            };
            (x, y)
        }
        None => (work.x + work.w - w - gap, work.y + gap),
    };
    // inside the work area; if it doesn't fit, its top-left corner is
    let min_x = work.x + gap;
    let min_y = work.y + gap;
    let max_x = (work.x + work.w - w - gap).max(min_x);
    let max_y = (work.y + work.h - h - gap).max(min_y);
    (x.clamp(min_x, max_x).round(), y.clamp(min_y, max_y).round())
}

/// The height the flyout asks for, kept to sane bounds (logical pixels).
pub fn height(asked: f64) -> f64 {
    if asked.is_finite() {
        asked.clamp(120.0, MAX_HEIGHT)
    } else {
        MAX_HEIGHT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1920.0,
        h: 1040.0, // taskbar 40 px at the bottom
    };

    #[test]
    fn above_the_tray_icon_right_aligned() {
        let icon = Rect {
            x: 1700.0,
            y: 1044.0,
            w: 24.0,
            h: 32.0,
        };
        assert_eq!(
            place(Some(icon), SCREEN, (400.0, 600.0), 8.0),
            (1324.0, 432.0)
        );
        // near the right edge: kept inside the work area
        let icon = Rect { x: 1900.0, ..icon };
        assert_eq!(
            place(Some(icon), SCREEN, (400.0, 600.0), 8.0),
            (1512.0, 432.0)
        );
        // taller than the room above it: kept inside too
        assert_eq!(place(Some(icon), SCREEN, (400.0, 1100.0), 8.0).1, 8.0);
    }

    #[test]
    fn under_the_icon_when_the_taskbar_is_at_the_top() {
        let work = Rect { y: 40.0, ..SCREEN };
        let icon = Rect {
            x: 1700.0,
            y: 4.0,
            w: 24.0,
            h: 32.0,
        };
        assert_eq!(place(Some(icon), work, (400.0, 600.0), 8.0), (1324.0, 48.0));
    }

    #[test]
    fn top_right_without_an_icon() {
        assert_eq!(place(None, SCREEN, (400.0, 600.0), 8.0), (1512.0, 8.0));
        // a second monitor to the left, with a top panel
        let work = Rect {
            x: -1280.0,
            y: 27.0,
            w: 1280.0,
            h: 1000.0,
        };
        assert_eq!(place(None, work, (400.0, 680.0), 8.0), (-408.0, 35.0));
    }

    #[test]
    fn asked_heights_are_bounded() {
        assert_eq!(height(512.4), 512.4);
        assert_eq!(height(5000.0), 680.0);
        assert_eq!(height(0.0), 120.0);
        assert_eq!(height(f64::NAN), 680.0);
    }
}
