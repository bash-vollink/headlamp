//! Window placement math. Pure functions, unit-tested for several display
//! layouts. Coordinates are "AX space": origin at the top-left of the primary
//! display, y grows downward (what the Accessibility API uses).

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Rect { x, y, w, h }
    }
    fn right(&self) -> f64 {
        self.x + self.w
    }
    fn bottom(&self) -> f64 {
        self.y + self.h
    }
    fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    fn intersection_area(&self, o: &Rect) -> f64 {
        let w = self.right().min(o.right()) - self.x.max(o.x);
        let h = self.bottom().min(o.bottom()) - self.y.max(o.y);
        if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
    }
    fn contains(&self, (px, py): (f64, f64)) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
    pub fn rounded(self) -> Rect {
        Rect::new(
            self.x.round(),
            self.y.round(),
            self.w.round(),
            self.h.round(),
        )
    }
}

/// One display: its full frame and the part not covered by the menu bar and Dock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub frame: Rect,
    pub visible: Rect,
}

/// Convert a Cocoa rect (origin bottom-left of the primary display, y up) to AX space.
pub fn from_cocoa(r: Rect, primary_height: f64) -> Rect {
    Rect::new(r.x, primary_height - (r.y + r.h), r.w, r.h)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Op {
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    LeftThird,
    CenterThird,
    RightThird,
    LeftTwoThirds,
    RightTwoThirds,
    Maximize,
    AlmostMaximize,
    Center,
    Restore,
    NextDisplay,
    PreviousDisplay,
}

impl Op {
    /// (id, title, keywords) for every command, in menu order.
    pub const ALL: &'static [(Op, &'static str, &'static str, &'static str)] = &[
        (Op::LeftHalf, "left-half", "Left Half", "window snap split"),
        (
            Op::RightHalf,
            "right-half",
            "Right Half",
            "window snap split",
        ),
        (Op::TopHalf, "top-half", "Top Half", "window snap split"),
        (
            Op::BottomHalf,
            "bottom-half",
            "Bottom Half",
            "window snap split",
        ),
        (Op::TopLeft, "top-left", "Top Left Quarter", "window corner"),
        (
            Op::TopRight,
            "top-right",
            "Top Right Quarter",
            "window corner",
        ),
        (
            Op::BottomLeft,
            "bottom-left",
            "Bottom Left Quarter",
            "window corner",
        ),
        (
            Op::BottomRight,
            "bottom-right",
            "Bottom Right Quarter",
            "window corner",
        ),
        (Op::LeftThird, "left-third", "Left Third", "window"),
        (
            Op::CenterThird,
            "center-third",
            "Center Third",
            "window middle",
        ),
        (Op::RightThird, "right-third", "Right Third", "window"),
        (
            Op::LeftTwoThirds,
            "left-two-thirds",
            "Left Two Thirds",
            "window",
        ),
        (
            Op::RightTwoThirds,
            "right-two-thirds",
            "Right Two Thirds",
            "window",
        ),
        (
            Op::Maximize,
            "maximize",
            "Maximize Window",
            "window fill zoom full",
        ),
        (
            Op::AlmostMaximize,
            "almost-maximize",
            "Almost Maximize Window",
            "window fill",
        ),
        (Op::Center, "center", "Center Window", "window middle"),
        (
            Op::Restore,
            "restore",
            "Restore Window Size",
            "window undo previous",
        ),
        (
            Op::NextDisplay,
            "next-display",
            "Move Window to Next Display",
            "window screen monitor",
        ),
        (
            Op::PreviousDisplay,
            "previous-display",
            "Move Window to Previous Display",
            "window screen monitor",
        ),
    ];

    pub fn from_id(id: &str) -> Option<Op> {
        Self::ALL
            .iter()
            .find(|(_, i, _, _)| *i == id)
            .map(|(op, ..)| *op)
    }
}

/// The screen a window is on: most overlap, else the one containing its
/// center, else the first.
pub fn screen_index(window: &Rect, screens: &[Screen]) -> usize {
    let best = screens
        .iter()
        .enumerate()
        .map(|(i, s)| (i, s.frame.intersection_area(window)))
        .max_by(|a, b| a.1.total_cmp(&b.1));
    match best {
        Some((i, a)) if a > 0.0 => i,
        _ => screens
            .iter()
            .position(|s| s.frame.contains(window.center()))
            .unwrap_or(0),
    }
}

/// Where the window should go. `None` for `Restore` (handled by the caller)
/// or with no screens.
pub fn target(op: Op, window: Rect, screens: &[Screen]) -> Option<Rect> {
    if screens.is_empty() || op == Op::Restore {
        return None;
    }
    let idx = screen_index(&window, screens);
    let v = screens[idx].visible;
    let part = |fx: f64, fy: f64, fw: f64, fh: f64| {
        Rect::new(v.x + v.w * fx, v.y + v.h * fy, v.w * fw, v.h * fh)
    };
    let r = match op {
        Op::LeftHalf => part(0.0, 0.0, 0.5, 1.0),
        Op::RightHalf => part(0.5, 0.0, 0.5, 1.0),
        Op::TopHalf => part(0.0, 0.0, 1.0, 0.5),
        Op::BottomHalf => part(0.0, 0.5, 1.0, 0.5),
        Op::TopLeft => part(0.0, 0.0, 0.5, 0.5),
        Op::TopRight => part(0.5, 0.0, 0.5, 0.5),
        Op::BottomLeft => part(0.0, 0.5, 0.5, 0.5),
        Op::BottomRight => part(0.5, 0.5, 0.5, 0.5),
        Op::LeftThird => part(0.0, 0.0, 1.0 / 3.0, 1.0),
        Op::CenterThird => part(1.0 / 3.0, 0.0, 1.0 / 3.0, 1.0),
        Op::RightThird => part(2.0 / 3.0, 0.0, 1.0 / 3.0, 1.0),
        Op::LeftTwoThirds => part(0.0, 0.0, 2.0 / 3.0, 1.0),
        Op::RightTwoThirds => part(1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0),
        Op::Maximize => v,
        Op::AlmostMaximize => part(0.05, 0.05, 0.9, 0.9),
        Op::Center => centered(window.w, window.h, &v),
        Op::NextDisplay | Op::PreviousDisplay => {
            if screens.len() < 2 {
                return Some(window);
            }
            let order = display_order(screens);
            let pos = order.iter().position(|&i| i == idx).unwrap_or(0);
            let next = if op == Op::NextDisplay {
                order[(pos + 1) % order.len()]
            } else {
                order[(pos + order.len() - 1) % order.len()]
            };
            move_between(window, &v, &screens[next].visible)
        }
        Op::Restore => unreachable!(),
    };
    Some(r.rounded())
}

/// Displays sorted left to right, then top to bottom (stable "next" order).
fn display_order(screens: &[Screen]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..screens.len()).collect();
    order.sort_by(|&a, &b| {
        let (fa, fb) = (screens[a].frame, screens[b].frame);
        fa.x.total_cmp(&fb.x).then(fa.y.total_cmp(&fb.y))
    });
    order
}

fn centered(w: f64, h: f64, v: &Rect) -> Rect {
    let (w, h) = (w.min(v.w), h.min(v.h));
    Rect::new(v.x + (v.w - w) / 2.0, v.y + (v.h - h) / 2.0, w, h)
}

/// Keep the window's position and size relative to the visible area.
fn move_between(win: Rect, from: &Rect, to: &Rect) -> Rect {
    let rx = (win.x - from.x) / from.w;
    let ry = (win.y - from.y) / from.h;
    let rw = (win.w / from.w).min(1.0);
    let rh = (win.h / from.h).min(1.0);
    let w = to.w * rw;
    let h = to.h * rh;
    let x = (to.x + to.w * rx).clamp(to.x, to.x + to.w - w);
    let y = (to.y + to.h * ry).clamp(to.y, to.y + to.h - h);
    Rect::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1512×982 MacBook: 37 px menu bar (notch), no Dock on screen.
    fn laptop() -> Screen {
        Screen {
            frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
            visible: Rect::new(0.0, 37.0, 1512.0, 945.0),
        }
    }
    /// 2560×1440 external to the right of the laptop, menu bar 25 px, Dock 80 px at the bottom.
    fn external_right() -> Screen {
        Screen {
            frame: Rect::new(1512.0, -200.0, 2560.0, 1440.0),
            visible: Rect::new(1512.0, -175.0, 2560.0, 1335.0),
        }
    }
    /// 1920×1080 external to the left (negative x), Dock on its left edge (70 px).
    fn external_left() -> Screen {
        Screen {
            frame: Rect::new(-1920.0, 0.0, 1920.0, 1080.0),
            visible: Rect::new(-1850.0, 25.0, 1850.0, 1055.0),
        }
    }
    /// 1920×1080 stacked above the laptop.
    fn external_above() -> Screen {
        Screen {
            frame: Rect::new(-204.0, -1080.0, 1920.0, 1080.0),
            visible: Rect::new(-204.0, -1055.0, 1920.0, 1055.0),
        }
    }

    const WIN: Rect = Rect::new(100.0, 100.0, 800.0, 600.0);

    #[test]
    fn halves_and_quarters_respect_the_menu_bar() {
        let s = [laptop()];
        assert_eq!(
            target(Op::LeftHalf, WIN, &s),
            Some(Rect::new(0.0, 37.0, 756.0, 945.0))
        );
        assert_eq!(
            target(Op::RightHalf, WIN, &s),
            Some(Rect::new(756.0, 37.0, 756.0, 945.0))
        );
        assert_eq!(
            target(Op::TopHalf, WIN, &s),
            Some(Rect::new(0.0, 37.0, 1512.0, 473.0))
        );
        // 472.5 rounds up; bottom half starts at 37 + 472.5.
        assert_eq!(
            target(Op::BottomHalf, WIN, &s),
            Some(Rect::new(0.0, 510.0, 1512.0, 473.0))
        );
        assert_eq!(
            target(Op::BottomRight, WIN, &s),
            Some(Rect::new(756.0, 510.0, 756.0, 473.0))
        );
        assert_eq!(target(Op::Maximize, WIN, &s), Some(laptop().visible));
    }

    #[test]
    fn thirds_tile_the_screen() {
        let s = [laptop()];
        let l = target(Op::LeftThird, WIN, &s).unwrap();
        let c = target(Op::CenterThird, WIN, &s).unwrap();
        let r = target(Op::RightThird, WIN, &s).unwrap();
        assert_eq!((l.x, l.w), (0.0, 504.0));
        assert_eq!((c.x, c.w), (504.0, 504.0));
        assert_eq!((r.x, r.w), (1008.0, 504.0));
        assert_eq!(target(Op::LeftTwoThirds, WIN, &s).unwrap().w, 1008.0);
        assert_eq!(target(Op::RightTwoThirds, WIN, &s).unwrap().x, 504.0);
    }

    #[test]
    fn center_and_almost_maximize() {
        let s = [laptop()];
        assert_eq!(
            target(Op::Center, WIN, &s),
            Some(Rect::new(356.0, 210.0, 800.0, 600.0))
        );
        // Bigger than the screen: clamped to the visible area.
        let huge = Rect::new(0.0, 0.0, 3000.0, 3000.0);
        assert_eq!(target(Op::Center, huge, &s), Some(laptop().visible));
        let am = target(Op::AlmostMaximize, WIN, &s).unwrap();
        assert_eq!(am, Rect::new(76.0, 84.0, 1361.0, 851.0));
    }

    #[test]
    fn operations_use_the_screen_the_window_is_on() {
        let s = [laptop(), external_right()];
        let on_ext = Rect::new(2000.0, 100.0, 800.0, 600.0);
        assert_eq!(screen_index(&on_ext, &s), 1);
        assert_eq!(
            target(Op::LeftHalf, on_ext, &s),
            Some(Rect::new(1512.0, -175.0, 1280.0, 1335.0))
        );
        // Straddling: the screen with more of the window wins.
        let straddle = Rect::new(1300.0, 0.0, 800.0, 600.0);
        assert_eq!(screen_index(&straddle, &s), 1);
        // Negative coordinates and a left Dock.
        let s = [laptop(), external_left()];
        let on_left = Rect::new(-1500.0, 200.0, 600.0, 400.0);
        assert_eq!(
            target(Op::Maximize, on_left, &s),
            Some(external_left().visible)
        );
        assert_eq!(
            target(Op::RightHalf, on_left, &s),
            Some(Rect::new(-925.0, 25.0, 925.0, 1055.0))
        );
    }

    #[test]
    fn next_display_cycles_left_to_right() {
        let s = [laptop(), external_right(), external_left()];
        // Laptop → right external → left external (wraps) → laptop.
        let a = target(Op::NextDisplay, WIN, &s).unwrap();
        assert_eq!(screen_index(&a, &s), 1);
        // The right external is last; next wraps to the leftmost (left external).
        let b = target(Op::NextDisplay, a, &s).unwrap();
        assert_eq!(screen_index(&b, &s), 2);
        let c = target(Op::NextDisplay, b, &s).unwrap();
        assert_eq!(screen_index(&c, &s), 0);
    }

    #[test]
    fn display_order_is_spatial() {
        let s = [laptop(), external_right(), external_left()];
        assert_eq!(display_order(&s), vec![2, 0, 1]);
        let a = target(Op::PreviousDisplay, WIN, &s).unwrap();
        assert_eq!(screen_index(&a, &s), 2);
        let back = target(Op::NextDisplay, a, &s).unwrap();
        assert_eq!(screen_index(&back, &s), 0);
    }

    #[test]
    fn moving_keeps_relative_size_and_stays_inside() {
        let s = [laptop(), external_above()];
        let m = target(Op::NextDisplay, WIN, &s).unwrap();
        let v = external_above().visible;
        assert!(
            m.x >= v.x
                && m.y >= v.y
                && m.x + m.w <= v.x + v.w + 0.5
                && m.y + m.h <= v.y + v.h + 0.5
        );
        // 800/1512 of the width carries over.
        assert_eq!(m.w, (1920.0 * 800.0 / 1512.0_f64).round());
        // A single display: nothing moves.
        assert_eq!(target(Op::NextDisplay, WIN, &[laptop()]), Some(WIN));
    }

    #[test]
    fn cocoa_to_ax_conversion() {
        // Primary 982 high; a screen above it in Cocoa has y = 982.
        let r = from_cocoa(Rect::new(-204.0, 982.0, 1920.0, 1080.0), 982.0);
        assert_eq!(r, external_above().frame);
        // The laptop's visible frame in Cocoa: y = 0 (no Dock), height 945.
        assert_eq!(
            from_cocoa(Rect::new(0.0, 0.0, 1512.0, 945.0), 982.0),
            laptop().visible
        );
    }

    #[test]
    fn every_op_has_an_id() {
        for (op, id, ..) in Op::ALL {
            assert_eq!(Op::from_id(id), Some(*op));
        }
        assert_eq!(Op::from_id("nope"), None);
    }
}
