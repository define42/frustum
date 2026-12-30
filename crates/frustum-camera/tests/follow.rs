use frustum_camera::{chase, first_person, Follow, Frame};
use frustum_physics::Collider;
use std::f64::consts::FRAC_PI_2;

fn wall(z: f64) -> Collider {
    Collider::solid([-3., 0., z], [3., 12., z + 0.1])
}

fn sample(camera: &mut Follow, scene: &[Collider], now: f64) -> Frame {
    camera.frame(scene, [0.; 3], 0., 0., 14., Some(now))
}

#[test]
fn contracts_immediately_and_settles_without_player_movement() {
    let mut camera = Follow::default();
    let open = sample(&mut camera, &[], 0.);
    assert_eq!(open, chase(&[][..], [0.; 3], 0., 0., 14.));
    let blocked = sample(&mut camera, &[wall(7.4)], 16.);
    assert_eq!(blocked.eye[2], 7.);
    assert!(!camera.settling());
    let mut frame = sample(&mut camera, &[], 10_000.);
    assert!((7. ..9.).contains(&frame.eye[2]));
    assert!(camera.settling());
    for i in 1..=60 {
        let next = sample(&mut camera, &[], 10_000. + 16. * f64::from(i));
        assert!(next.eye[2] >= frame.eye[2] && next.eye[2] <= 14.);
        frame = next;
    }
    assert_eq!(frame, open);
    assert!(!camera.settling());
}

#[test]
fn recovery_tracks_the_new_pivot_and_direction_without_cutting_a_corner() {
    let mut camera = Follow::default();
    sample(&mut camera, &[wall(7.4)], 0.);
    // The old-to-new eye diagonal crosses this pillar. The new ray does not.
    let pillar = Collider::solid([0., 0., 4.], [6., 9., 7.]);
    let frame = camera.frame(&[pillar][..], [1., 1., 0.], FRAC_PI_2, 0., 14., Some(16.));
    assert_eq!(frame.target, [1., 4.25, 0.]);
    assert!(frame.eye[2].abs() < 1e-8);
    assert!((8. ..15.).contains(&frame.eye[0]));
    assert!(camera.settling());
    assert_eq!(sample(&mut camera, &[wall(6.4)], 32.).eye[2], 6.);
    assert!(!camera.settling());
}

#[test]
fn eye_level_has_a_release_margin_and_the_shifted_ray_clears_low_beams() {
    let mut camera = Follow::default();
    let first = first_person([0.; 3], 0., 0.);
    for (i, z) in [4.8, 5.1, 4.8, 5.6].into_iter().enumerate() {
        assert_eq!(sample(&mut camera, &[wall(z)], i as f64 * 16.), first);
        assert!(!camera.settling());
    }
    // Only the raised pivot on the way out can hit this beam.
    let lintel = Collider::solid([-3., 4.15, 1.5], [3., 4.8, 2.]);
    let emerging = sample(&mut camera, &[lintel], 64.);
    assert!(!emerging.show_avatar);
    assert!(camera.settling());
    assert!((0. ..=1.1).contains(&emerging.eye[2]));
    assert!((3.25..first.eye[1]).contains(&emerging.eye[1]));
    for i in 1..=8 {
        sample(&mut camera, &[lintel], 64. + 16. * f64::from(i));
    }
    assert!(sample(&mut camera, &[lintel], 208.).show_avatar);
}

#[test]
fn extension_uses_elapsed_time_and_reduced_motion_skips_it() {
    let mut camera = Follow::default();
    let mut other = Follow::default();
    for follow in [&mut camera, &mut other] {
        sample(follow, &[wall(7.4)], 0.);
    }
    sample(&mut camera, &[], 10.);
    let a = sample(&mut camera, &[], 20.);
    let b = sample(&mut other, &[], 20.);
    assert!((a.eye[2] - b.eye[2]).abs() < 1e-8);
    let restored = camera.frame(&[][..], [0.; 3], 0., 0., 14., None);
    assert_eq!(restored.eye[2], 14.);
    assert!(!camera.settling());
    assert_eq!(
        camera
            .frame(&[wall(7.4)][..], [0.; 3], 0., 0., 14., None)
            .eye[2],
        7.
    );
    assert_eq!(sample(&mut camera, &[], 40.), restored);
}
