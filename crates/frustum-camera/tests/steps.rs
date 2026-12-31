use frustum_camera::{first_person, Follow, StepHeight, EYE_HEIGHT};
use frustum_physics::{Collider, Scene, HEIGHT, STEP_HEIGHT};

struct NoQueries;
impl Scene for NoQueries {
    fn visit(&self, _: [f64; 2], _: [f64; 2], _: &mut dyn FnMut(Collider)) {
        panic!("no clearance query needed inside the standing volume");
    }
}

#[test]
fn a_step_after_idle_eases_at_the_same_rate_and_stops_exactly() {
    let mut slow = StepHeight::default();
    let mut fast = StepHeight::default();
    let goal = [0.2, 1., -0.5];
    for camera in [&mut slow, &mut fast] {
        assert_eq!(camera.sample(&NoQueries, [0.; 3], Some(0.)), [0.; 3]);
    }
    let mut previous = 0.;
    for tick in 1..=30 {
        let t = f64::from(tick) * 32.;
        let [x, y, z] = slow.sample(&NoQueries, goal, Some(10_000. + t));
        fast.sample(&NoQueries, goal, Some(t - 16.));
        let other = fast.sample(&NoQueries, goal, Some(t));
        assert_eq!([x, z], [goal[0], goal[2]]);
        assert!((y - other[1]).abs() < 1e-10);
        assert!(y >= previous && y - previous < 0.31 && y <= goal[1]);
        if tick == 6 {
            assert!(y > 0.95);
        }
        previous = y;
    }
    assert_eq!(previous, goal[1]);
}

#[test]
fn descent_eases_in_the_open_and_respects_a_low_beam_even_in_chase_fallback() {
    let descend = |scene: &[Collider]| {
        let mut steps = StepHeight::default();
        steps.sample(&NoQueries, [0., STEP_HEIGHT, 0.], Some(0.));
        steps.sample(scene, [0.; 3], Some(16.))
    };
    assert!(descend(&[])[1] > 1.8);
    let beam = Collider::solid([-2., HEIGHT, -2.], [2., HEIGHT + 1., 2.]);
    let wall = Collider::solid([-2., 0., 2.], [2., 8., 2.2]);
    let scene = &[beam, wall][..];
    let pivot = descend(scene);
    let eye = first_person(pivot, 0., 0.);
    assert!(eye.eye[1] > EYE_HEIGHT && eye.eye[1] <= HEIGHT - 0.4);
    let chase = Follow::default().frame(scene, pivot, 0., 0., 14., Some(16.));
    assert_eq!(chase, eye);
}

#[test]
fn rising_steps_reverse_without_overshoot_and_interrupted_motion_resets() {
    let mut steps = StepHeight::default();
    let mut sample = |x, y, time| steps.sample(&NoQueries, [x, y, 0.], time)[1];
    assert_eq!(sample(0., 0., Some(0.)), 0.);
    let up = sample(0., 1., Some(16.));
    let down = sample(0., 0., Some(32.));
    assert!(0. < down && down < up);
    // Disabled easing or a jump clears any residual vertical velocity.
    assert_eq!(sample(0., 1., None), 1.);
    assert_eq!(sample(0., 2., Some(64.)), 2.);
    assert_eq!(sample(0., 1., Some(32.)), 1.); // clock reset
    assert_eq!(sample(0., -0.2, Some(48.)), -0.2);
    assert_eq!(sample(0., 1., Some(64.)), 1.);
    assert_eq!(sample(32., 2., Some(80.)), 2.);
    assert_eq!(sample(32., 6., Some(96.)), 6.);
}
