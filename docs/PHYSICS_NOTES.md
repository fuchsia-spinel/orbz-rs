# Physics notes (Rise Above transporter shot, shot power, sticky shot)

What was found and changed, and what is still an approximation. None of it could be built or run when it was written: run the
unit tests and play Rise Above before committing to it.

## Rise Above: the accelerator ("super shot transporter") shot hit one star, then missed the other two

Facts from `riseabove.mis`:

- The four end accelerators at (+-200, +-380, 1000) have `power = 225` and fire along +-Y.
- On the adjacent platform (x = +-200) three stars sit on one arc: (200, -119, 981), the bonus star (200, 0, 984.8), (200, 119, 981).
  The heights fit a ballistic arc with the port's gravity (3 * 9.81 m/s^2) at 225 m/s, apex at y = 0. The middle of the map also has a
  stack of five stars 20 m apart above (0, 0). Neither can be hit "in succession" if the first star reflects the ball.
- A pure ballistic flight from the accelerator reaches the first star at t = 1.12 s. Before the change the star was solid and the response
  (`v += n * ((1 + 0.3) * vn + 0.05)`) sent the ball back at 30 % speed, so the second and third star were never reached.

Changes (`crates/orbz-game/src/ball.rs`):

- `TARGETS_BOUNCE`: with `false` a ball scores a star or power-up on the first touch (the usual `onCollision` event, so scoring, the
  hit emitter and the fade are unchanged) and flies on through it at full speed. `BallState::through` remembers the targets it is
  overlapping so one touch scores once. With `true` (the current setting) stars collide like any other solid and bounce the ball.
  It was `false` for a while, but that made every non-sticky ball pass through every star, which broke ordinary star collisions, so
  it is `true` again.
- `BallState::pierce` keeps the Rise Above accelerator shot working: a ball that gets a velocity while it sits on an accelerator
  (the script moves it to the accelerator's transform in `acceleratorHit` and calls `setVelocity` in `acceleratorExit`; `Ball::setVelocity`
  checks for an `accelerator.dts` course target within 2 m) scores each star on the first touch and flies on through at full speed, even
  with `TARGETS_BOUNCE = true`. Only stars (`startarget.dts`, `World::stars`): power-ups and every other solid still stop and bounce the
  ball, accelerator shot or not (it used to fly through every course target, power-ups included). The flag is cleared by the next `setVelocity` and when the ball stops. A sticky ball still scores and
  drops. On the network the flag travels in bit 3 of `BallRec::events` (state, not an event; the dust and splash code only reads bits
  0 to 2) so a client that predicts from the host's state flies through the stars too.
- A sticky ball scores and drops (velocity zeroed). The exe does this for every object that is not terrain or interior (`FUN_004c4400`).
- Accelerator, teleportal and magnet touches are now tested along the ball's path in the tick (`segment_dist`), not only at its end
  point. At 225 m/s the ball moves 7.2 m per tick and could jump over a trigger.

What the exe really does (decompile, `FUN_004c4720` / `FUN_004c4400`), for whoever continues:

- Every contact whose object type lacks `0x8000` (ItemObjectType) goes through the bounce function, so stars appear to bounce in the exe
  too. The exe sweeps a box (the ball's datablock has `radius = 0.02`; we use `BALL_RADIUS = 0.9`) and takes the contact normal from the
  hit polygon's face. A flat star hit near its rim by that box deflects the ball very little, which is probably how the original map
  works. We approximate that by not deflecting at all. If the original turns out to deflect a little, the place to change is the
  `!TARGETS_BOUNCE` branch in `advance`.
- Type mask values in the exe: CourseTarget `0x200000`, Ball `0x80000000`; `objs.rs::TYPE_MASKS` has them at bits 26 and 27. Scripts
  only use the names, so nothing breaks, but a raw-number comparison would.

## Shot power weaker at higher resolutions

The power meter is a `GuiAnimatedBitmapCtrl` at 25 frames/second, and the shot's `%power` is the frame the script reads with
`getFrame()` when the player clicks. Two things made that depend on the screen's frame rate (a bigger window on the software renderer
means fewer frames a second):

1. (first fix) After each step the control reset its clock to "now" and threw away the part of the elapsed time that was not yet a
   whole frame, so the meter ran at 15 to 24 frames/second instead of 25. It now keeps the remainder (`AnimBmp::acc`).
2. (this fix) The control was only stepped once per screen frame, and the main loop handled input *before* it advanced the clock for
   the frame. So a click read the meter as of the previous frame: the lower the frame rate, the staler the frame, and on the rising
   half of the meter that is a weaker shot. Now the position is a function of elapsed time only (`canvas::anim_advance`: a bounce
   or wrap uses exactly the overshoot, however the steps were split over screen frames), `getFrame()`/`isPlaying()`/`stop()` bring
   the control up to the clock first (`canvas::step_anim_bitmap`), and the main loops (`sdlwin.rs`, `win.rs`) advance the clock to
   real time right before they hand a key or mouse button to the game.

What is left is the real time between the click and the clock read (microseconds), not a frame. The server side (`shootBall`: camera
direction * power) does not depend on the resolution.

Still worth knowing:

- `Kind::AnimButton` in `canvas.rs` has a similar frame clock (harmless for gameplay).
- `orbz-game/src/lib.rs::tick` runs at most 8 physics ticks per screen frame and drops the rest. Below 4 frames/second the game slows
  down (flight paths stay the same, the ball just moves slower in real time).

## Rise Above: the catching teleportals triggered far inside their spheres

The mission is right: `teleportal1` (z = 15, scale 80.5) and the rings (scale 40 or 80, z = 200..600) are big spheres whose shell the
falling ball runs into below the platforms. In the exe a teleportal is touched where its `Collision-1` mesh is (a closed sphere of
radius 11.02 * scale, 887 m for `teleportal1`; the ball's sweep only counts faces it moves into). The port tested a *filled* sphere of
`0.9 + 0.85 * extent * scale` around the middle (757 m for `teleportal1`), so the ball had to fall about 130 m past the visible
shell before it was caught: the teleporters felt as if they were not there, and the placement was not exact.

Now (`ball.rs` `hull_touch`, `scene.rs` `SceneInner::triggers`): a teleportal's collision mesh is built like a star's, but it is a
trigger, not an obstacle (`World::contacts` skips it). The ball scores a touch when its swept sphere runs into the outside of a face
it is moving towards. Inside the hull, or leaving it (a ball launched from a teleportal's middle), touches nothing, as in the exe.
Accelerators and magnets keep the sphere test for now (the same change would apply to them: their shapes have collision meshes too).
