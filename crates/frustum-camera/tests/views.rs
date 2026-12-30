use frustum_camera::{
    chase, first_person, Frame, Mode, DEFAULT_DISTANCE, DEFAULT_PITCH, EYE_HEIGHT,
};
use frustum_physics::Collider;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

fn follow(scene: &[Collider]) -> Frame {
    chase(scene, [0.; 3], 0., DEFAULT_PITCH, DEFAULT_DISTANCE)
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-8, "{a} ≠ {b}");
}

#[test]
fn cycling_and_looking_from_the_eyes_use_the_same_conventions() {
    assert_eq!(Mode::default(), Mode::Chase);
    assert_eq!(Mode::Chase.next(), Mode::First);
    assert_eq!(Mode::First.next(), Mode::Explorer);
    assert_eq!(Mode::Explorer.next(), Mode::Chase);
    let north = first_person([-8., 1., 25.], 0., 0.);
    assert_eq!(north.eye, [-8., 1. + EYE_HEIGHT, 25.]);
    assert_eq!(north.target, [-8., north.eye[1], 24.]);
    assert!(!north.show_avatar);
    let west = first_person([0.; 3], FRAC_PI_2, FRAC_PI_4);
    close(west.target[0], -FRAC_PI_4.cos());
    close(west.target[1], EYE_HEIGHT - FRAC_PI_4.sin());
    close(west.target[2], 0.);
}

#[test]
fn open_chase_uses_the_requested_distance_and_pivot() {
    let north = follow(&[]);
    assert!(north.show_avatar);
    assert_eq!(north.target, [0., 3.25, 0.]);
    close(north.eye[1], 3.25 + 14. * DEFAULT_PITCH.sin());
    close(north.eye[2], 14. * DEFAULT_PITCH.cos());
    let west = chase(&[][..], [12., -1., 9.], FRAC_PI_2, 0., 11.);
    close(west.eye[0], 23.);
    close(west.eye[1], 2.25);
    close(west.eye[2], 9.);
}

#[test]
fn thin_walls_and_near_plane_corners_pull_in_regardless_of_visit_order() {
    let far = Collider::solid([-2., 0., 11.], [2., 12., 12.]);
    let corner = |x| Collider::solid([x, 0., 8.], [4., 10., 8.001]);
    let near = corner(0.35);
    let a = follow(&[far, near]);
    assert_eq!(a, follow(&[near, far]));
    assert!(a.show_avatar);
    close(a.eye[2], 7.6);
    close(a.eye[1] - a.target[1], 7.6 * DEFAULT_PITCH.tan());
    assert_eq!(follow(&[corner(0.41)]), follow(&[]));
}

#[test]
fn too_little_space_returns_the_actual_first_person_pose() {
    let wall = Collider::solid([-2., 0., 2.], [2., 10., 3.]);
    let first = first_person([0.; 3], 0., DEFAULT_PITCH);
    assert_eq!(follow(&[wall]), first);
    assert_eq!(chase(&[][..], [0.; 3], 0., DEFAULT_PITCH, -1.), first);
}

#[test]
fn lowering_a_ceiling_keeps_the_figure_visible_and_gradually_flattens_pitch() {
    let open = follow(&[]);
    let mut previous = open.eye[1];
    for step in 0..=50 {
        let y = 8.25 - f64::from(step) / 20.;
        let ceiling = Collider::solid([-8., y, -2.], [8., y + 0.2, 20.]);
        let frame = follow(&[ceiling]);
        assert!(frame.show_avatar);
        close(frame.eye[2], open.eye[2]);
        assert!(frame.eye[1] <= y - 0.4);
        assert!((0.0..0.06).contains(&(previous - frame.eye[1])));
        previous = frame.eye[1];
    }
}

#[test]
fn camera_can_look_under_a_beam_then_rise_beyond_it() {
    let beam = Collider::solid([-2., 6., 5.], [2., 6.2, 9.]);
    let frame = follow(&[beam]);
    assert!(frame.eye[1] > 6.2);
    close(frame.eye[2], follow(&[]).eye[2]);
    let at_far_edge = frame.target[1] + (frame.eye[1] - frame.target[1]) * 9.4 / frame.eye[2];
    assert!(at_far_edge < 5.6);
}

#[test]
fn flatter_path_is_checked_again_against_a_wall_cleared_by_the_original_ray() {
    let roof = Collider::solid([-8., 6., -1.], [8., 7., 20.]);
    let wall = Collider::solid([-2., 0., 8.5], [2., 5., 9.]);
    assert_eq!(follow(&[wall]), follow(&[]));
    let frame = follow(&[roof, wall]);
    assert!(frame.show_avatar);
    close(frame.eye[2], 8.1);
    assert!(frame.eye[1] < 5.);
}

#[test]
fn looking_up_keeps_the_camera_above_terrain_and_water() {
    let floor = Collider::solid([-20., -1., -20.], [20., 0., 20.]);
    for collider in [floor, Collider::water(floor.min, floor.max)] {
        let frame = chase(&[collider][..], [0.; 3], -FRAC_PI_2, -DEFAULT_PITCH, 14.);
        assert!(frame.show_avatar && frame.eye[1] >= 0.4 && frame.eye[1] < 0.41);
        close(frame.eye[0], -follow(&[]).eye[2]);
    }
}

#[test]
fn clipping_at_large_signed_coordinates_keeps_box_clearance() {
    let edge = 17_179_869_184.;
    let wall = Collider::solid([edge, -100., -edge], [edge + 8., 100., edge]);
    let view = chase(&[wall][..], [edge - 7., 1., -edge + 3.], FRAC_PI_2, 0., 14.);
    assert!(view.show_avatar);
    assert!((edge - view.eye[0] - 0.4).abs() < 0.00001);
}

#[test]
fn invalid_controls_stay_finite_and_extremes_remain_bounded() {
    let v = chase(&[][..], [0.; 3], f64::NAN, f64::INFINITY, f64::NAN);
    assert_eq!(v.eye, [0., 3.25, DEFAULT_DISTANCE]);
    let v = chase(&[][..], [0.; 3], 0., 0., f64::MAX);
    close(v.eye[2], 64.);
    let high = first_person([0.; 3], 0., FRAC_PI_2);
    assert!(high.target[2] < 0. && high.target[1] < high.eye[1]);
}

#[test]
fn submerged_chase_camera_can_cross_the_waterline_but_not_the_bed() {
    let pool = [
        Collider::water([-20., -10., -20.], [20., 0., 20.]),
        Collider::solid([-20., -11., -20.], [20., -10., 20.]),
    ];
    let up = chase(&pool[..], [0., -5., 0.], 0., DEFAULT_PITCH, 14.);
    assert!(up.show_avatar && up.eye[1] > 0.);
    let down = chase(&pool[..], [0., -9., 0.], 0., -DEFAULT_PITCH, 14.);
    assert!(down.show_avatar && down.eye[1] >= -9.6 && down.eye[1] < 0.);
}
