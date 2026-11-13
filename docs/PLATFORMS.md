# Running on macOS and Linux

The Mac and Linux builds read **the same game folder as the Windows build**: the original install (`main.cs`, `fps/`, `common/`,
`profiles/`, the `.dso` files and all) plus any course packs. Nothing is converted and the Windows executable and DLLs can stay
where they are.

    Orbz/                 <- the folder you already use on Windows
      main.cs  fps/  common/  ...
      orbz.exe            <- Windows build (ignored on Mac/Linux)
      orbz                <- Linux build (or orbz-macos-arm64 / -x86_64, renamed)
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
case instead of creating a second `common` folder next to `Common`. Tested with a copy of the whole game folder in which every file
and folder name has the opposite case: the menu renders pixel-identical, and no stray folders appear.

## Install SDL2

* Debian / Ubuntu: `sudo apt install libsdl2-2.0-0` (Mesa's OpenGL comes with the graphics driver)
* Fedora: `sudo dnf install SDL2`
* macOS: `brew install sdl2`, or copy `libSDL2-2.0.0.dylib` next to the binary

## Status (what is and is not verified)

Verified on Linux under Xvfb with Mesa llvmpipe: window, GL renderer, mouse clicks, Escape, SDL audio against the dummy driver,
GL parity tests through both context types, upper-case game folder. **Not verified:** a real macOS machine (CI builds and
smoke-tests the macOS binary headless; nobody has played it), a real GPU on Linux, sound through a real device, fullscreen,
in-game relative mouse aiming, video-mode changes and a window manager (Xvfb has none). Report what you see.
