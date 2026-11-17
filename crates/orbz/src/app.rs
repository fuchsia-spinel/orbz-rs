//! Command line, interpreter set-up and the main loop.

#[cfg(not(feature = "aead"))]
use crate::crypto::CryptoState;
use crate::netobj::{self, NetOptions};
use orbz_net::{Target, TlsPolicy};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use torquescript::Interp;

pub const USAGE: &str = "\
orbz - Orbz game runtime (script host)

usage: orbz [options] [-- game arguments]

  --root DIR         add a game folder (repeatable; searched in the order given; default: the folder orbz.exe is in)
  --server URL       ranking/master server, https://host[:port] (also ORBZ_SERVER or `server =` in orbz.cfg). TLS only.
  --ca-file FILE     extra trusted CA certificates (PEM) for a private server certificate
  --key-file FILE    key file (64 hex chars) for encrypt()/decrypt() (also ORBZ_KEY, ORBZ_KEY_FILE, ORBZ_PASSPHRASE)
  --exec FILE        entry script (default main.cs)
  --headless         do not open a window (scripts only); the fallback when no window can be opened
  --seconds N        stop after N seconds of simulated time (default: run until the game quits)
  --screenshot FILE  headless: run the scripts, then write the canvas to FILE (PNG) and exit
  --renderer MODE    auto (default: OpenGL when a context can be created), gpu (fail without one) or software (also ORBZ_RENDERER)
  --size WxH         window / canvas size (default 1024x768)
  --wait MS          with --screenshot: simulated milliseconds to run before the shot (default 1500)
  --after MS         with --screenshot: simulated milliseconds to run after the last click (default 800)
  --eval CODE        with --screenshot: run script code after the clicks (repeatable; debugging aid)
  --click X,Y        with --screenshot: move the pointer there and click once before the shot (repeatable)
  --realtime         with --screenshot: pace simulated time to the clock (for two processes talking to each other)
  -h, --help         this text
";

#[derive(Debug, Default, Clone)]
pub struct Options {
    pub roots: Vec<PathBuf>,
    pub server: Option<String>,
    pub ca_file: Option<PathBuf>,
    pub key_file: Option<PathBuf>,
    pub entry: String,
    pub seconds: Option<u64>,
    pub screenshot: Option<PathBuf>,
    pub wait_ms: u64,
    pub after_ms: u64,
    pub evals: Vec<String>,
    pub size: (i32, i32),
    /// `--size` was given: the canvas keeps it instead of following the saved video preferences
    pub size_given: bool,
    pub clicks: Vec<(i32, i32)>,
    pub game_args: Vec<String>,
    pub help: bool,
    pub headless: bool,
    pub renderer: String,
    pub realtime: bool,
}

pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Options, String> {
    let mut o = Options { entry: "main.cs".into(), wait_ms: 1500, after_ms: 800, size: crate::sys::SCREEN, ..Default::default() };
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{} needs a value", name));
        match a.as_str() {
            "-h" | "--help" => o.help = true,
            "--headless" => o.headless = true,
            "--renderer" => {
                let v = val("--renderer")?;
                if !matches!(v.as_str(), "auto" | "gpu" | "software") {
                    return Err("--renderer needs auto, gpu or software".into());
                }
                o.renderer = v;
            }
            "--root" => o.roots.push(PathBuf::from(val("--root")?)),
            "--server" => o.server = Some(val("--server")?),
            "--ca-file" => o.ca_file = Some(PathBuf::from(val("--ca-file")?)),
            "--key-file" => o.key_file = Some(PathBuf::from(val("--key-file")?)),
            "--exec" => o.entry = val("--exec")?,
            "--seconds" => o.seconds = Some(val("--seconds")?.parse().map_err(|_| "--seconds needs a number".to_string())?),
            "--screenshot" => o.screenshot = Some(PathBuf::from(val("--screenshot")?)),
            "--size" => {
                let v = val("--size")?;
                let p: Vec<i32> = v.split(|c| c == 'x' || c == 'X').filter_map(|t| t.trim().parse().ok()).collect();
                if p.len() != 2 || p[0] < 320 || p[1] < 240 || p[0] > 4096 || p[1] > 4096 {
                    return Err("--size needs WxH (at least 320x240)".into());
                }
                o.size = (p[0], p[1]);
                o.size_given = true;
            }
            "--wait" => o.wait_ms = val("--wait")?.parse().map_err(|_| "--wait needs a number".to_string())?,
            "--eval" => o.evals.push(val("--eval")?),
            "--realtime" => o.realtime = true,
            "--after" => o.after_ms = val("--after")?.parse().map_err(|_| "--after needs a number".to_string())?,
            "--click" => {
                let v = val("--click")?;
                let p: Vec<i32> = v.split(',').filter_map(|t| t.trim().parse().ok()).collect();
                if p.len() != 2 {
                    return Err("--click needs X,Y".into());
                }
                o.clicks.push((p[0], p[1]));
            }
            "--" => {
                o.game_args = it.collect();
                break;
            }
            other => return Err(format!("unknown option '{}' (see --help)", other)),
        }
    }
    if o.roots.is_empty() {
        o.roots = default_roots(std::env::current_exe().ok().as_deref(), &std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    }
    if o.renderer.is_empty() {
        o.renderer = std::env::var("ORBZ_RENDERER").ok().filter(|s| matches!(s.as_str(), "auto" | "gpu" | "software")).unwrap_or_else(|| "auto".into());
    }
    if o.server.is_none() {
        o.server = std::env::var("ORBZ_SERVER").ok().filter(|s| !s.is_empty());
    }
    // `orbz.cfg` next to the executable fills in whatever the command line and environment left unset
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf())) {
        if let Ok(text) = std::fs::read_to_string(dir.join(SETTINGS_FILE)) {
            apply_settings(&mut o, &text, &dir)?;
        }
    }
    Ok(o)
}

/// Settings file read from the executable's folder, so a dropped-in `orbz.exe` can be set up without a command line.
pub const SETTINGS_FILE: &str = "orbz.cfg";

/// Apply `key = value` lines (`#` comments): `server`, `ca-file` (relative to `base`). Only fills what is still unset.
pub fn apply_settings(o: &mut Options, text: &str, base: &std::path::Path) -> Result<(), String> {
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let (k, v) = line.split_once('=').ok_or_else(|| format!("{} line {}: expected key = value", SETTINGS_FILE, n + 1))?;
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().trim_matches('"'));
        match k.as_str() {
            "server" => {
                if o.server.is_none() && !v.is_empty() {
                    o.server = Some(v.to_string());
                }
            }
            "ca-file" => {
                if o.ca_file.is_none() && !v.is_empty() {
                    let p = PathBuf::from(v);
                    o.ca_file = Some(if p.is_absolute() { p } else { base.join(p) });
                }
            }
            other => return Err(format!("{} line {}: unknown setting '{}' (server, ca-file)", SETTINGS_FILE, n + 1, other)),
        }
    }
    Ok(())
}

/// Where the game's files are when `--root` isn't given: the folder the executable is in (so dropping `orbz.exe` into the
/// original install just works), and first the current folder if that is itself a game folder (a `main.cs` or `fps`).
pub fn default_roots(exe: Option<&std::path::Path>, cwd: &std::path::Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if cwd.join("main.cs").is_file() || cwd.join("fps").is_dir() {
        roots.push(cwd.to_path_buf());
    }
    if let Some(dir) = exe.and_then(|e| e.parent()) {
        let dir = dir.to_path_buf();
        let same = |a: &PathBuf, b: &PathBuf| match (a.canonicalize(), b.canonicalize()) {
            (Ok(x), Ok(y)) => x == y,
            _ => a == b,
        };
        if !roots.iter().any(|r| same(r, &dir)) {
            roots.push(dir);
        }
    }
    if roots.is_empty() {
        roots.push(cwd.to_path_buf());
    }
    roots
}

/// Check a server URL the way the engine will: TLS is mandatory, so `http://` is an error.
pub fn validate_server(url: &str) -> Result<String, String> {
    let t = Target::parse(url, TlsPolicy::Always).map_err(|e| format!("--server {}: {}", url, e))?;
    Ok(if t.port == 443 { format!("https://{}", t.host) } else { format!("https://{}:{}", t.host, t.port) })
}

pub fn build(opts: &Options) -> Result<Interp, String> {
    let ca_pem = match &opts.ca_file {
        Some(p) => Some(std::fs::read(p).map_err(|e| format!("--ca-file {}: {}", p.display(), e))?),
        None => None,
    };
    // fail at start-up, not at the first login, if the CA bundle is unusable
    orbz_net::DefaultConnector::new(ca_pem.clone()).validate().map_err(|e| format!("--ca-file: {}", e))?;

    #[cfg(feature = "aead")]
    let crypto = crate::crypto::keys::state(crate::crypto::keys::KeySource { file: opts.key_file.clone() });
    #[cfg(not(feature = "aead"))]
    let crypto = CryptoState::none();

    let mut it = Interp::new();
    it.roots.clear();
    for r in &opts.roots {
        it.add_root(r.clone());
    }
    crate::install(&mut it, NetOptions { ca_pem, request_timeout: None }, crypto);
    crate::extend_originals(&mut it);
    orbz_gui::install(&mut it, opts.size, !opts.size_given);
    orbz_game::install(&mut it);
    // the game layer registers single-player stand-ins for the hosting functions; the real ones replace them
    crate::browse::register(&mut it);
    if opts.renderer != "software" {
        match orbz_gl::create() {
            Ok(g) => {
                eprintln!("orbz: renderer: hardware, {}", orbz_world::raster::GpuBackend::describe(&g));
                orbz_game::scene::set_gpu(&it, Box::new(g));
            }
            Err(e) if opts.renderer == "gpu" => return Err(format!("--renderer gpu: no OpenGL context ({})", e)),
            Err(e) => eprintln!("orbz: no hardware renderer ({}); using the software rasterizer", e),
        }
    }

    if let Some(s) = &opts.server {
        it.set_global("pref::Net::RankServer", validate_server(s)?);
    }
    it.set_global("Game::argc", (opts.game_args.len() + 1) as f64);
    it.set_global("Game::argv0", "orbz.exe");
    for (i, a) in opts.game_args.iter().enumerate() {
        it.set_global(&format!("Game::argv{}", i + 1), a.as_str());
    }
    Ok(it)
}

/// What the engine does when the game ends, however it ends (the quit button, the window's close button, `quit()`): runs the
/// scripts' `onExit()`, which writes the preferences (graphics settings, the chosen orb, the saved login) so the next start finds
/// them. Without this nothing set in the menus survives.
pub fn shutdown(it: &mut Interp) {
    if it.has_function("", "onExit") {
        it.call("onExit", &[]);
    }
}

/// Run until the scripts call `quit()` (or `--seconds` of simulated time have passed).
pub fn run_loop(it: &mut Interp, entry: &str, seconds: Option<u64>) {
    it.exec_file(entry);
    let start = Instant::now();
    loop {
        netobj::pump(it);
        let now = start.elapsed().as_millis() as u64;
        it.advance_time(now);
        orbz_game::tick(it);
        if it.quit {
            break;
        }
        if let Some(s) = seconds {
            if now >= s * 1000 {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

/// Run the scripts for `wait_ms` of simulated time, then render the canvas to a PNG file.
pub fn screenshot(it: &mut Interp, entry: &str, wait_ms: u64, clicks: &[(i32, i32)], after_ms: u64, evals: &[String], path: &std::path::Path) -> Result<(), String> {
    let realtime = std::env::var("ORBZ_REALTIME").is_ok();
    let clock = Instant::now();
    it.exec_file(entry);
    let mut t = 0u64;
    let render_frames = true;
    let tp = std::env::var("ORBZ_TICKPROF").is_ok();
    let stats = std::cell::RefCell::new((Duration::ZERO, Duration::ZERO, Duration::ZERO, 0u32));
    let run_until = |it: &mut Interp, t: &mut u64, until: u64| {
        while *t <= until {
            let s0 = Instant::now();
            netobj::pump(it);
            it.advance_time(*t);
            orbz_gui::canvas::tick(it);
            let s1 = Instant::now();
            if *t % 64 == 0 && render_frames {
                let gui = orbz_gui::canvas::gui(it);
                let (w, h) = gui.0.borrow().screen;
                let mut surf = orbz_gfx::Surface::new(w as usize, h as usize);
                orbz_gui::render::render(it, &gui, &mut surf);
            }
            let s2 = Instant::now();
            orbz_game::tick(it);
            if tp {
                let mut st = stats.borrow_mut();
                let d = s2.elapsed();
                st.0 += s1 - s0;
                st.1 += d;
                st.2 = st.2.max(d);
                st.3 += 1;
                let whole = s0.elapsed();
                if whole > Duration::from_millis(20) {
                    eprintln!("STALL sim t={} ms: frame took {:.1} ms (scripts {:.1}, gui {:.1}, game tick {:.1})", *t, whole.as_secs_f64() * 1000.0, (s1 - s0).as_secs_f64() * 1000.0, (s2 - s1).as_secs_f64() * 1000.0, d.as_secs_f64() * 1000.0);
                }
            }
            *t += 16;
            if realtime {
                let due = Duration::from_millis(*t);
                if let Some(d) = due.checked_sub(clock.elapsed()) {
                    std::thread::sleep(d);
                }
            }
        }
    };
    run_until(it, &mut t, wait_ms);
    for &(x, y) in clicks {
        orbz_gui::input::mouse_move(it, (x, y));
        let u = t + 160;
        run_until(it, &mut t, u);
        orbz_gui::input::mouse_button(it, true);
        let u = t + 100;
        run_until(it, &mut t, u);
        orbz_gui::input::mouse_button(it, false);
        let u = t + 800;
        run_until(it, &mut t, u);
    }
    let u = t + after_ms;
    run_until(it, &mut t, u);
    for e in evals {
        // "@wait MS" lets simulated time pass; anything else is script source
        if let Some(ms) = e.strip_prefix("@wait ") {
            let u = t + ms.trim().parse::<u64>().unwrap_or(0);
            run_until(it, &mut t, u);
            continue;
        }
        it.eval_str(e);
        let u = t + 100;
        run_until(it, &mut t, u);
    }
    if tp {
        let st = stats.borrow();
        let n = st.3.max(1) as f64;
        eprintln!("TICKPROF over {} frames: scripts {:.2} ms/frame, game tick {:.2} ms/frame (worst {:.1} ms)", st.3, st.0.as_secs_f64() * 1000.0 / n, st.1.as_secs_f64() * 1000.0 / n, st.2.as_secs_f64() * 1000.0);
    }
    let gui = orbz_gui::canvas::gui(it);
    let (w, h) = gui.0.borrow().screen;
    let mut surf = orbz_gfx::Surface::new(w as usize, h as usize);
    orbz_gui::render::render(it, &gui, &mut surf);
    if let Some(n) = std::env::var("ORBZ_BENCH").ok().and_then(|v| v.parse::<u32>().ok()) {
        // frame cost: one full GUI+3D render per iteration, plus the BGRA conversion the window layer does
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let _ = orbz_game::scene::prof_take();
        let (mut t_render, mut t_conv, mut t_tick) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
        for i in 0..n {
            it.advance_time(t + i as u64 * 16);
            orbz_gui::canvas::tick(it);
            let a = Instant::now();
            orbz_gui::render::render(it, &gui, &mut surf);
            let a2 = Instant::now();
            orbz_game::tick(it);
            t_tick += a2.elapsed();
            t_render += a.elapsed();
            let b = Instant::now();
            for (d, s) in bgra.chunks_exact_mut(4).zip(surf.img.data.chunks_exact(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            }
            t_conv += b.elapsed();
        }
        let p = orbz_game::scene::prof_take();
        eprintln!("BENCH stages/frame: world {:.1} gpu {:.1} copy {:.1} ms", p[0] * 1000.0 / n as f64, p[1] * 1000.0 / n as f64, p[2] * 1000.0 / n as f64);
        eprintln!("BENCH tick {:.1} ms per frame", t_tick.as_secs_f64() * 1000.0 / n as f64);
        eprintln!("BENCH {}x{}: render {:.1} ms, convert {:.1} ms per frame", w, h, t_render.as_secs_f64() * 1000.0 / n as f64, t_conv.as_secs_f64() * 1000.0 / n as f64);
    }
    for m in gui.0.borrow().res.missing.iter() {
        eprintln!("missing resource: {}", m);
    }
    std::fs::write(path, orbz_gfx::png::encode(&surf.img)).map_err(|e| format!("{}: {}", path.display(), e))
}

pub fn run(opts: Options) -> i32 {
    match build(&opts) {
        Ok(mut it) => {
            if opts.realtime {
                std::env::set_var("ORBZ_REALTIME", "1");
            }
            if let Some(path) = &opts.screenshot {
                return match screenshot(&mut it, &opts.entry, opts.wait_ms, &opts.clicks, opts.after_ms, &opts.evals, path) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("orbz: {}", e);
                        1
                    }
                };
            }
            #[cfg(windows)]
            {
                if !opts.headless {
                    let code = crate::win::run(&mut it, &opts.entry);
                    shutdown(&mut it);
                    return code;
                }
            }
            #[cfg(unix)]
            {
                if !opts.headless {
                    match crate::sdlwin::run(&mut it, &opts.entry) {
                        Ok(code) => {
                            shutdown(&mut it);
                            return code;
                        }
                        Err(e) => eprintln!("orbz: cannot open a window ({}); running headless (use --screenshot to see the canvas)", e),
                    }
                }
            }
            #[cfg(not(any(unix, windows)))]
            eprintln!("orbz: no window layer on this platform; running headless (use --screenshot to see the canvas)");
            run_loop(&mut it, &opts.entry, opts.seconds);
            shutdown(&mut it);
            0
        }
        Err(e) => {
            eprintln!("orbz: {}", e);
            2
        }
    }
}

#[cfg(test)]
mod default_roots_tests {
    use super::{apply_settings, default_roots, Options};
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orbz_roots_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn exe_folder_is_the_root_when_started_from_elsewhere() {
        let game = tmp("game");
        let elsewhere = tmp("elsewhere");
        let r = default_roots(Some(&game.join("orbz.exe")), &elsewhere);
        assert_eq!(r, vec![game]);
    }

    #[test]
    fn double_click_has_one_root() {
        let game = tmp("dbl");
        std::fs::write(game.join("main.cs"), "").unwrap();
        let r = default_roots(Some(&game.join("orbz.exe")), &game);
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn a_game_folder_as_cwd_wins_over_the_exe_folder() {
        let game = tmp("cwdgame");
        std::fs::create_dir_all(game.join("fps")).unwrap();
        let bin = tmp("bin");
        let r = default_roots(Some(&bin.join("orbz")), &game);
        assert_eq!(r, vec![game, bin]);
    }

    #[test]
    fn without_an_exe_path_the_current_folder_is_used() {
        let here = tmp("noexe");
        assert_eq!(default_roots(None, &here), vec![here]);
    }

    #[test]
    fn settings_file_fills_only_what_is_unset() {
        let base = PathBuf::from("/games/orbz");
        let mut o = Options::default();
        apply_settings(&mut o, "# comment\nserver = https://master.example\nca-file = ca.pem\n", &base).unwrap();
        assert_eq!(o.server.as_deref(), Some("https://master.example"));
        assert_eq!(o.ca_file, Some(base.join("ca.pem")));
        let mut o = Options { server: Some("https://cli.example".into()), ..Default::default() };
        apply_settings(&mut o, "server = https://master.example", &base).unwrap();
        assert_eq!(o.server.as_deref(), Some("https://cli.example"));
        assert!(apply_settings(&mut Options::default(), "colour = red", &base).is_err());
        assert!(apply_settings(&mut Options::default(), "no equals sign", &base).is_err());
    }
}

#[cfg(test)]
mod shutdown_tests {
    use super::shutdown;
    use torquescript::Interp;

    #[test]
    fn the_games_on_exit_script_runs_when_the_game_ends() {
        let mut it = Interp::new();
        it.eval_str("function onExit() { $ranOnExit = $ranOnExit + 1; }");
        shutdown(&mut it);
        assert_eq!(it.get_global("ranOnExit").as_num(), 1.0);
    }

    #[test]
    fn a_game_without_on_exit_just_ends() {
        let mut it = Interp::new();
        shutdown(&mut it);
        assert!(it.get_global("ranOnExit").as_string().is_empty());
    }
}
