# Frustum physics

A fixed-step character controller for a type-42 minifigure. The controller handles movement, gravity, jumping, stairs, wall sliding, head clearance, swimming and landing. It works with a slice of boxes or any implementation of `Scene`. [Frustum world](../frustum-world/README.md) implements `Scene` using local terrain and template queries.

## Try it in Rust

Add `frustum-physics` as a path dependency. Positions use studs on every axis. The origin of the player is the midpoint between its feet, with positive Y pointing up.

```rust
use frustum_physics::{Collider, Input, Player, STEP_HEIGHT};

fn main() -> Result<(), String> {
    let floor = Collider::solid([-10., -1., -5.], [10., 0., 5.]);
    let stair = Collider::solid([4., 0., -5.], [10., STEP_HEIGHT, 5.]);
    let scene = &[floor, stair][..];
    let mut player = Player::spawn(scene, [0., 0., 0.])?;
    let walk = Input { movement: [1., 0.], ..Input::default() };
    for _ in 0..60 {
        player.step(scene, walk);
    }
    let state = player.state();
    assert!(state.grounded && state.position[0] > 4.);
    assert_eq!(state.position[1], STEP_HEIGHT);
    player.step(scene, Input { jump: true, ..walk });
    assert!(player.state().velocity[1] > 0.);
    Ok(())
}
```

## Driving a player

* Advance once per `DT` (1/60 second). In a renderer, accumulate elapsed seconds and consume whole ticks. Keep the fractional remainder for the next frame.
* Pass a world-space `[x,z]` movement vector. Lengths below one give analog control. Full speed is 8.5 studs/s walking or 14 studs/s sprinting, including diagonals.
* Press jump to launch at 19.5 studs/s against gravity of 52 studs/s². The peak is about 3.5 studs above takeoff. Release before jumping again. A short grace period permits jumps just after leaving an edge or just before landing.
* `state()` returns foot position, velocity, ground contact, cumulative horizontal travel and the respawn count. Falling below Y = −64 outside water returns the player to the starting point. `respawn()` also does this on demand. Teleports add no walking distance.

## Contact damage and spawn rules

Set `Collider::damage_per_second` on a solid support. A grounded player takes the highest rate among supports at the highest contact point. Seams do not multiply damage. Jumping or walking on a higher bridge stops contact damage. Mark a safe floor with `blocks_spawn` to exclude it from spawn and resume positions. Damaging surfaces always exclude spawning.

The browser and server accumulate fractional HP at 60 ticks per second. After two seconds without damage the player recovers 10 HP per second. At zero HP the player respawns with 100 HP. Snapshots expose `health` and `damagePerSecond` and preserve fractional damage and recovery timing.

## Swimming

Walk into water to wade. In water deeper than four studs (12 Quad layers), the player floats with their feet four studs below the surface. Hold `sprint` to dive or `jump` to swim up. Release both to drift back to the surface. The player can stay underwater indefinitely.

Wading and swimming use the same movement vector as walking, at up to six studs per second. River currents add drift while swimming. Move towards a bank at the surface to climb up to one Full brick above the waterline. Hold `jump` while moving into a higher bank to climb up to ten Quad layers above the waterline. The player still needs clearance under bridges and other overhangs.

## Collision contract

The upright body has a radius of one stud and a height of 5.75 studs. A centered player can pass through a two-stud gap. On dry ground the player automatically steps up or down two studs (six Quad layers). Higher obstacles require a jump. Each tick sweeps horizontally along X then Z and resolves vertical contacts. The body stays upright even when its visual pose changes.

By default, `Scene::visit_player` uses the solid boxes from `Scene::visit`. To make a flight of stairs continuous, replace its treads in `visit_player` with a solid box and the `Uphill` direction from the foot of the stairs to the landing. The player stands on the highest point within the circular footprint. Use `Uphill::Corner` for two faces meeting at a diagonal ridge that rises toward a single high corner. Two overlapping perpendicular inclines form a valley. Keep the deck and ceiling as separate boxes. Camera queries still see the individual steps through `visit`.

Set `Collider::sole_lift` to the height of any surface detail under the boots. The controller copies this to `State::sole_lift` on the highest supporting surface. At a level seam it uses the larger lift across the footprint. The lift is zero in the air or while floating. Add it to the rendered avatar’s Y coordinate only. Collision tests, jumps and camera tracking all use `State::position`.

Return all solid and water boxes touching the X/Z query rectangle in `Scene::visit`. Use finite coordinates and ordered minima and maxima. Supply a `Collider::water` volume from the bed to the surface and a separate solid floor at the bed. The center of the feet determines which volume applies. Override `Scene::current` to supply X/Z drift in studs per second. The default is still water.

Keep the scene stable between steps and spawn a new player after changing the ground or obstacles. Spawn and resume points must be dry. `Player::resume` checks that the original start and saved feet are both supported at their saved heights. If an updated incline leaves a checkpoint above the surface, the multiplayer server falls back to a safe spawn. Each player owns its own motion state. The crate does not simulate forces between players or loose bricks.

Run `cargo test --locked -p frustum-physics` from the repository root.
