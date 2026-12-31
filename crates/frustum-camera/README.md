# Frustum Camera

The camera uses the same absolute stud coordinates and +Y up axis as
`frustum-physics`. Supply the player's sole center and two angles in radians.
Yaw zero looks north (−Z), positive yaw turns toward −X, and positive pitch
looks down. Pitch is limited to ±89° so a look-at transform has a stable up
vector.

```rust
use frustum_camera::{chase, Mode, DEFAULT_DISTANCE, DEFAULT_PITCH};
use frustum_physics::Collider;

let floor = Collider::solid([-20., -1., -20.], [20., 0., 20.]);
let feet = [0., 0., 0.];
let view = chase(&[floor][..], feet, 0., DEFAULT_PITCH, DEFAULT_DISTANCE);
assert!(view.show_avatar);
assert!(view.eye[2] > feet[2]);
assert_eq!(Mode::Chase.next(), Mode::First);
```

Use `Frame.eye` and `Frame.target` for the renderer's look-at transform. The
serialized fields are `eye`, `target` and `showAvatar`. Starting in the default
chase view, `Mode::next()` cycles through first person and explorer, then
returns to chase. First person hides the local figure and places the eye
4.65 studs above the feet. Explorer leaves the free camera to the host.

Chase aims at chest height, 3.25 studs above the feet. It sweeps a box with
0.4 studs of clearance from there to the requested eye, so even thin walls
between the player and camera pull the view inward. Water blocks the camera while the player is on dry ground. Once the
feet submerge, the camera can follow the player through the surface. In a tunnel or near the ground the camera tries a shallower angle,
keeping the original horizontal reach when clear. Each call to `chase` visits the scene
at most twice and allocates no storage. The maximum reach is 64 studs.
Below 4.5 studs of usable distance the camera switches to first person.

Supply a valid player position with standing clearance. For a single frame
use `chase`. For animation, keep a `Follow::default()` per viewer and call
`Follow::frame` with the current animation timestamp in milliseconds. Use
`None` for reduced motion. Continue drawing while `settling()` is true even
if the player stops moving. Reset the camera when switching views.

To smooth walking steps, keep a `StepHeight::default()` per viewer. Call
`sample` with the physical feet and the animation timestamp while grounded.
Pass `None` when airborne or using reduced motion. Feed the returned position
to `first_person` or `Follow::frame` and keep drawing until its height matches
the feet again. Use the actual feet for the avatar and interactions. Reset
both camera states when respawning or changing views.

The camera pulls in immediately and eases back along the current clear
sightline. It waits for 5.25 studs of clearance before leaving eye level
to avoid flicker near doorways. During that transition it checks the ray
from the moving pivot once more. When clearance changes under a doorway,
the camera eases automatic tilt only when the adjusted sightline is safe.
Turning still updates the view immediately.
