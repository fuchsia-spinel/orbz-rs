//! The game layer: everything the original executable did between the script interpreter and the
//! renderer for a running match. Client and server share one process (and one object table), so the
//! "network" between them is a message queue that calls the same script entry points the real
//! protocol would.

pub mod audio;
pub mod ball;
pub mod conn;
pub mod hud;
pub mod fx;
pub mod input;
pub mod misc;
pub mod net;
#[cfg(test)]
mod net_test;
pub mod objs;
pub mod particles;
pub mod scene;
pub mod wire;

use torquescript::Interp;

pub fn install(it: &mut Interp) {
    it.ext_insert(std::rc::Rc::new(Clock(std::cell::Cell::new(0))));
    conn::install(it);
    net::install(it);
    misc::install(it);
    objs::install(it);
    scene::install(it);
    input::install(it);
    ball::install(it);
    particles::install(it);
    fx::install(it);
    hud::install(it);
    audio::install(it);
}

/// Call once per frame after the canvas has been drawn.
pub fn tick(it: &mut Interp) {
    input::tick(it);
    // fixed-step simulation, like the engine's 32 ms tick
    let now = it.sim_time;
    let clock = it.ext_get::<Clock>().unwrap();
    let mut last = clock.0.get();
    if last == 0 {
        last = now;
    }
    let mut n = 0;
    let remote = net::is_client(it);
    while last + ball::TICK_MS <= now && n < 8 {
        if !remote {
            ball::step(it);
        } else {
            net::predict_step(it);
        }
        particles::step(it);
        last += ball::TICK_MS;
        n += 1;
    }
    if n == 8 {
        last = now;
    }
    clock.0.set(last);
    if remote {
        // the host's physics ticks arrive as messages; they set how far between them a frame falls
        objs::objs(it).0.borrow_mut().own_frac = now.saturating_sub(last) as f32 / ball::TICK_MS as f32;
        net::client_tick(it);
    } else {
        objs::objs(it).0.borrow_mut().tick_frac = now.saturating_sub(last) as f32 / ball::TICK_MS as f32;
        net::host_tick(it);
    }
    scene::tick(it);
    // build the mission's scene (and bake its shadows) a few milliseconds per frame while the loading screen shows,
    // so the first 3D frame does not have to
    if scene::prepare(it, std::time::Duration::from_millis(6)) {
        scene::warm_up(it);
    }
    audio::tick(it);
}

pub struct Clock(pub std::cell::Cell<u64>);
