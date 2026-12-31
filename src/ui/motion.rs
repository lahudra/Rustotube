use super::*;
use std::time::Instant;
pub const ANIMATE: usize = 70;
struct Tween {
    time: Instant,
    ms: f32,
}
impl Tween {
    fn new(ms: f32) -> Self {
        Self {
            time: Instant::now(),
            ms,
        }
    }
    fn left(&self) -> f32 {
        (1. - self.time.elapsed().as_secs_f32() * 1000. / self.ms)
            .clamp(0., 1.)
            .powi(3)
    }
}
pub struct Motion {
    running: bool,
    enabled: bool,
    hover: Tween,
    previous: Action,
    appear: Tween,
    load: Tween,
    scroll: Option<(i32, i32, Tween)>,
}
impl Motion {
    pub fn new(hwnd: HWND) -> Self {
        let mut on = 1i32;
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut on as *mut i32).cast(),
                0,
            );
        }
        let mut m = Self {
            running: false,
            enabled: on != 0,
            hover: Tween::new(1.),
            previous: Action::None,
            appear: Tween::new(250.),
            load: Tween::new(1.),
            scroll: None,
        };
        m.arm(hwnd);
        m
    }
    fn arm(&mut self, hwnd: HWND) {
        if self.enabled && !self.running {
            self.running = unsafe { SetTimer(hwnd, ANIMATE, 16, None) } != 0;
        }
    }
    pub fn restart(&mut self, hwnd: HWND, home: bool) {
        self.scroll = None;
        if home {
            self.appear = Tween::new(250.)
        } else {
            self.load = Tween::new(1850.)
        }
        self.arm(hwnd)
    }
    pub fn hover(&mut self, hwnd: HWND, old: Action) {
        self.previous = old;
        self.hover = Tween::new(130.);
        self.arm(hwnd)
    }
    pub fn level(&self, a: Action, current: Action) -> f32 {
        let t = if self.enabled { self.hover.left() } else { 0. };
        if a == current {
            1. - t
        } else if a == self.previous {
            t
        } else {
            0.
        }
    }
    pub fn progress(&self) -> f32 {
        if self.enabled {
            0.1 + (1. - self.load.left()) * 0.82
        } else {
            0.8
        }
    }
    pub fn entrance(&self) -> f32 {
        if self.enabled { self.appear.left() } else { 0. }
    }
    pub fn cancel(&mut self) {
        self.scroll = None
    }
}
impl Browser {
    pub fn wheel(&mut self, delta: i32) {
        let target = (self.motion.scroll.as_ref().map_or(self.scroll, |x| x.1) + delta)
            .clamp(0, self.max_scroll());
        if self.motion.enabled {
            self.motion.scroll = Some((
                self.scroll,
                target,
                Tween::new(if delta.abs() > self.screen.px(200) {
                    340.
                } else {
                    210.
                }),
            ));
            self.motion.arm(self.hwnd)
        } else {
            self.scroll_to(target)
        }
    }
    pub fn frame(&mut self) {
        let mut busy = false;
        let s = self.screen;
        if let Some((start, end, t)) = &self.motion.scroll {
            let f = t.left();
            let pos = *end + ((*start - *end) as f32 * f).round() as i32;
            if f > 0. {
                busy = true
            } else {
                self.motion.cancel()
            }
            self.scroll_to(pos)
        }
        if self.home() && self.motion.entrance() > 0. {
            busy = true;
            let search = s.area(Action::Search);
            self.dirty(rect(
                search.left - s.px(18),
                search.top - s.px(120),
                search.right - search.left + s.px(36),
                s.px(346),
            ))
        }
        if self.loading && self.motion.load.left() > 0. {
            busy = true;
            self.dirty(s.area(Action::Address))
        }
        if self.motion.hover.left() > 0. || !busy {
            for a in [self.motion.previous, self.hover] {
                if !matches!(a, Action::Link(_) | Action::Track | Action::None) {
                    let r = if let Action::Quick(i) = a {
                        s.pin_area(i, self.pins.len())
                    } else {
                        s.area(a)
                    };
                    self.dirty(inset(r, -s.px(14)))
                }
            }
        }
        if !busy && self.motion.hover.left() == 0. {
            self.motion.running = false;
            unsafe {
                KillTimer(self.hwnd, ANIMATE);
            }
        }
    }
}
