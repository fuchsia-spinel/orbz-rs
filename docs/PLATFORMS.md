# Running on macOS and Linux

The Mac and Linux builds read **the same game folder as the Windows build**: the original install (`main.cs`, `fps/`, `common/`,
`profiles/`, the `.dso` files and all) plus any course packs. Nothing is converted and the Windows executable and DLLs can stay
where they are.

    Orbz/                 <- the folder you already use on Windows
      main.cs  fps/  common/  ...
      orbz.exe            <- Windows build (ignored on Mac/Linux)
      orbz                <- Linux build (or orbz-macos-arm64, renamed)
      orbz.cfg            <- optional: server = https://..., ca-file = ...

Run `./orbz` from anywhere: the game folder is the folder the binary is in (or the current folder when that is a game folder),
`--root DIR` picks another.

## What the platform layer is

| job | Windows | macOS / Linux |
|---|---|---|
| window, keyboard, mouse, cursor | Win32 + GDI (`win.rs`) | SDL2, loaded at run time (`orbz-sdl`, `sdlwin.rs`) |
| sound | `waveOut` | SDL audio, same software mixer |
| OpenGL context | WGL | EGL first on Linux, otherwise an SDL (hidden window) context; macOS uses the SDL one (a legacy 2.1 context, which accepts the GLSL 1.20 the renderer uses) |
| 3D drawing, game rules, scripts, networking | shared | shared |

SDL2 is opened with `dlopen` when the game starts. The binary has no build-time dependency on it and starts without it: a missing
library or display gives one message and a headless run (`--screenshot` still works), a missing GL context falls back to the
software rasterizer, a missing audio device to silence. Library names tried: `libSDL2-2.0.so.0`, `libSDL2.so`, `libSDL2-2.0.0.dylib`,
`libSDL2.dylib`, the folder of the binary first, then Homebrew's and MacPorts' folders.

`$platform` stays `windows` on purpose: the scripts then show the same options (vertical sync, brightness) and the same look as the
Windows build. Key names are the engine's own (Windows virtual-key codes); SDL's keycodes are mapped to them in `orbz-sdl/src/keys.rs`.

## Case-sensitive file systems

Windows scripts say `common/ui/Foo.png` while the file may be `Common/UI/foo.PNG`. Lookups ignore case in every path component, and
files the game writes (`prefs.cs`, server prefs, recordings, high scores) reuse folders and files that already exist in another
case (the on-disk spelling is returned, so it also works on case-insensitive macOS and Windows disks) instead of creating a second `common` folder next to `Common`. Tested with a copy of the whole game folder in which every file
and folder name has the opposite case: the menu renders pixel-identical, and no stray folders appear.

## Display options: vertical sync and brightness (`crates/orbz/src/display.rs`)

The game's own Options menu still sets `$pref::Video::...` values; the port gives them meaning without touching the scripts.
* **Vertical sync** is a frame limiter at the monitor's refresh rate (measured from the display the window is on; 60 Hz if unknown). The port presents through the
  window surface rather than a GL swap, so there is no swap interval to ask the driver for; the limiter keeps the game from rendering frames the monitor will never show.
  It does not remove tearing the way a real swap interval does. Turned off, the game runs as fast as it can.
* **Brightness** is a lookup table applied to the presented pixels (0.5 is neutral; the exponent is 2^(2*(0.5-g))), on the window surface, so it also works with the software
  renderer and costs one table lookup per pixel on the presenter path only when the setting is not neutral.
* `$platform` stays `"windows"` on every platform so the scripts show these options.
* Not done on purpose: HiDPI scaling and switching the display's video mode. The game's canvas resolution is independent of the window size, and fullscreen scales the
  canvas to the desktop size instead of changing the monitor's mode.
* Verified: the table and timing maths (`cargo test -p orbz`, 5 tests) and the Linux/SDL path under Xvfb. **Not compiled:** the Windows presenter changes in `win.rs`
  (brightness, refresh rate through GetDeviceCaps, the limiter); the Windows toolchain is not available in the build environment, so the CI Windows job is the first compile.

## First-use hitches and the GPU path

* Scene objects and the terrain/interior shadow bake are built a few milliseconds per frame while the mission loads, not in one block, and a short warm-up (four hidden
  frames from different camera angles, then a few texture uploads per tick) makes the driver compile its shaders and upload the effect textures during loading instead of
  on the first shot. Measured under Xvfb/llvmpipe: the stall at mission start fell from about 415 ms to about 106 ms, and the first shot no longer uploads anything.
  **Not measured:** a real GPU, and the 1.1 s load on your machine; the mechanism is the same but the numbers will differ.
* GPU readback (matters on old PCs): the renderer uses pixel buffer objects when the driver reports them (version >= 2.1 or the extension) and falls back to a plain
  read otherwise; framebuffer entry points are looked up under their core, `EXT` and `ARB` names, so old drivers that only have the extension still work. If readback
  stays slow (over 22 ms on average for 40 frames) the 3D picture is drawn at 75 %, then 50 %, and scaled up; it returns to full size after 150 consistently fast frames.
  `ORBZ_NOSCALE=1` turns that off. Tests: `cargo test -p orbz-gl`, `-p orbz-game` (`gpu_scale_tests`). Only llvmpipe was available, so the thresholds are untuned on real hardware.

The macOS release is Apple silicon only (arm64). There is no prebuilt Intel Mac binary; on an Intel Mac build it yourself with `cargo build --release -p orbz`
(untested, like the rest of the macOS side).

## Install SDL2

* Debian / Ubuntu: `sudo apt install libsdl2-2.0-0` (Mesa's OpenGL comes with the graphics driver)
* Fedora: `sudo dnf install SDL2`
* macOS: `brew install sdl2`, or copy `libSDL2-2.0.0.dylib` next to the binary

## Status (what is and is not verified)

Verified on Linux under Xvfb with Mesa llvmpipe: window, GL renderer, mouse clicks, Escape, SDL audio against the dummy driver,
GL parity tests through both context types, upper-case game folder. **Not verified:** a real macOS machine (CI builds and
smoke-tests the macOS binary headless; nobody has played it), a real GPU on Linux, sound through a real device, fullscreen,
in-game relative mouse aiming, video-mode changes and a window manager (Xvfb has none). Report what you see.
