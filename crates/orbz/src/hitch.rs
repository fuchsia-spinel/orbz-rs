//! `ORBZ_FPS=1` hitch finder: times the phases of each frame and reports the ones that took far longer than they usually do, so a
//! stall can be pinned on scripts, drawing, game ticks or the window. Costs one clock read per phase when switched on, nothing otherwise.

use std::time::Instant;

pub struct Phases {
    on: bool,
    last: Instant,
    names: Vec<&'static str>,
    typical: Vec<f64>,
    now: Vec<f64>,
}

impl Phases {
    pub fn new() -> Phases {
        Phases { on: std::env::var("ORBZ_FPS").is_ok(), last: Instant::now(), names: Vec::new(), typical: Vec::new(), now: Vec::new() }
    }

    /// Start of a frame.
    pub fn begin(&mut self) {
        if self.on {
            self.last = Instant::now();
            for v in self.now.iter_mut() {
                *v = 0.0;
            }
        }
    }

    /// The time since the previous mark belongs to `name`.
    pub fn mark(&mut self, name: &'static str) {
        if !self.on {
            return;
        }
        let t = Instant::now();
        let ms = (t - self.last).as_secs_f64() * 1000.0;
        self.last = t;
        match self.names.iter().position(|n| *n == name) {
            Some(i) => self.now[i] += ms,
            None => {
                self.names.push(name);
                self.typical.push(ms);
                self.now.push(ms);
            }
        }
    }

    /// End of a frame: print the phases that spiked (more than 8 ms and more than three times their usual cost), then learn from this frame.
    pub fn end(&mut self, at_secs: f64, note: &str) {
        if !self.on {
            return;
        }
        for i in 0..self.names.len() {
            let (ms, typ) = (self.now[i], self.typical[i]);
            if ms > 8.0 && ms > typ * 3.0 {
                eprintln!("spike: {} {:.0} ms (usually {:.1}) at {:.1} s{}", self.names[i], ms, typ, at_secs, note);
            }
            // the typical cost follows slowly and ignores spikes, so a run of slow frames is still reported against the calm ones
            self.typical[i] = if ms > typ * 3.0 { typ + (ms - typ) * 0.01 } else { typ + (ms - typ) * 0.1 };
        }
    }
}
