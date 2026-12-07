# Changes since orbz-rs-36 (this is orbz-rs-39)

Nothing here has been compiled or run (the sandbox had no Rust toolchain): run `cargo test` and play-test.

- **Accelerator shots fly through stars only** (`ball.rs`): `BallState::pierce` used to skip every course target, power-ups
  included. `World::stars` (targets using `startarget.dts`) is now the only set a pierce shot flies through; power-ups and other
  solids stop it as usual. New test, existing test updated.
- **Field of view setting** (`scene.rs`, `qualityDlg.gui`): the 3D view reads `$cameraFov` (20..140, default 90, horizontal).
  `setDefaultFov` / `setFov` are real functions now. Quality dialog has a "Field of View" button (75 / 90 / 100 / 110) that sets
  `$pref::Player::defaultFov`.
- **Shot power independent of resolution / frame rate** (`orbz-gui` `canvas.rs`, `natives.rs`; `sdlwin.rs`, `win.rs`): the power
  meter position is a pure function of elapsed time (`anim_advance`), `getFrame` / `isPlaying` / `stop` evaluate it at the current
  clock, and the main loops advance the clock to real time before handing a click or key to the game. 3 tests.
- **Teleportals triggered where their collision mesh is** (`ball.rs` `hull_touch`, `scene.rs` `SceneInner::triggers`): fixes the
  Rise Above catching teleporters firing ~130 m inside their visible spheres. Applies to every teleportal in every mission.
  Accelerators and magnets still use the sphere test. 1 test.
- **`setTransform` keeps what the string does not give** (`objs.rs` `merge_transform`): exe 0x5d8720 starts from the object's own
  transform and only the numbers in the string replace it. `setTransform("")` therefore changes nothing and `"x y z"` only moves.
  The port put the object at the world origin. That matters for a teleportal with no link (Rise Above's exit hub, `teleportal2`):
  `teleportalExit` does `Ball.setTransform(%object.link.getTransform())`, which is `setTransform("")`, so a ball that came back
  down onto the hub was sent to (0, 0, 0), inside the ground, and never came to rest. 1 test.
- **`orbz-net` test diagnostics** (`link.rs`): `a_client_connects_and_talks_both_ways` has five stages and failed in CI with just
  "timed out". `wait_for` now names the stage that stalled. No transport code was changed (see the notes in the chat: the session
  recovery logic was modelled and does not explain a 20 s stall by itself).
- **Tools**: `tools/dso.py` (TorqueScript .dso v33 disassembler) and `tools/dsodec.py` (pseudo-decompiler) for auditing the shipped
  scripts against the original bytecode. Audit result: `powerups.cs` and the power-up parts of `game.cs` match the bytecode.
- **Not changed**: ball size (the exe's collision box is ~2.08 m wide, the port's sphere is 1.8 m; nothing was larger), missions.
- Docs: `PHYSICS_NOTES.md`, `README.md` updated.
