use frustum_physics::{
    Collider, Input, Player, State, DT, HEIGHT, RADIUS, SPRINT_SPEED, STEP_HEIGHT, WALK_SPEED,
};

const FLOOR: Collider = Collider {
    min: [-200., -1., -200.],
    max: [200., 0., 200.],
    water: false,
};

fn walk(movement: [f64; 2]) -> Input {
    Input {
        movement,
        ..Input::default()
    }
}

fn advance(scene: &[Collider], player: &mut Player, ticks: usize, input: Input) -> State {
    for _ in 0..ticks {
        player.step(scene, input);
    }
    player.state()
}

#[test]
fn spawn_requires_a_dry_floor_and_headroom() {
    assert!(Player::spawn(&[FLOOR][..], [0., 1., 0.]).is_err());
    assert!(Player::spawn(&[FLOOR][..], [f64::NAN, 0., 0.]).is_err());
    let water = Collider::water(FLOOR.min, FLOOR.max);
    assert!(Player::spawn(&[water][..], [0.; 3]).is_err());
    let ceiling = Collider::solid([-2., HEIGHT, -2.], [2., HEIGHT + 1., 2.]);
    let valid = [FLOOR, ceiling];
    let mut p = Player::spawn(&valid[..], [0.; 3]).unwrap();
    let state = advance(
        &valid,
        &mut p,
        60,
        Input {
            jump: true,
            ..Input::default()
        },
    );
    assert!(state.grounded);
    assert_eq!(state.position, [0.; 3]);
    let low = Collider::solid([-2., HEIGHT - 0.01, -2.], ceiling.max);
    assert!(Player::spawn(&[low, FLOOR][..], [0.; 3]).is_err());
}

#[test]
fn diagonal_speed_is_capped_and_stopping_works() {
    let scene = &[FLOOR][..];
    let mut player = Player::spawn(scene, [0.; 3]).unwrap();
    let run = Input {
        sprint: true,
        ..walk([1., 1.])
    };
    let start = advance(scene, &mut player, 60, run);
    let end = advance(scene, &mut player, 60, run);
    assert!((end.distance - start.distance - SPRINT_SPEED).abs() < 1e-8);
    assert_eq!(end.position[0], end.position[2]);
    let s = advance(scene, &mut player, 30, walk([0., -1.]));
    assert_eq!(s.velocity, [0., 0., -WALK_SPEED]);
    let s = advance(scene, &mut player, 30, walk([f64::INFINITY, f64::NAN]));
    assert_eq!(s.velocity, [0.; 3]);
    assert!(s.grounded);
}

#[test]
fn jump_has_one_apex_and_requires_release() {
    let scene = &[FLOOR][..];
    let mut p = Player::spawn(scene, [0.; 3]).unwrap();
    let jump = Input {
        jump: true,
        ..Input::default()
    };
    let mut peak: f64 = 0.;
    let mut launches = 0;
    for _ in 0..180 {
        let last = p.state();
        p.step(scene, jump);
        let s = p.state();
        if last.grounded && !s.grounded {
            launches += 1;
        }
        peak = peak.max(s.position[1]);
    }
    assert_eq!(launches, 1);
    assert!((3.4..3.7).contains(&peak));
    assert_eq!(p.state().position[1], 0.);
    p.step(scene, Input::default());
    p.step(scene, jump);
    assert!(p.state().velocity[1] > 0.);
}

#[test]
fn a_rising_head_hits_the_underside_of_a_thin_ceiling() {
    let scene = &[
        FLOOR,
        Collider::solid([-3., HEIGHT + 1., -3.], [3., HEIGHT + 1.01, 3.]),
    ][..];
    let mut p = Player::spawn(scene, [0.; 3]).unwrap();
    let mut high: f64 = 0.;
    for _ in 0..60 {
        p.step(
            scene,
            Input {
                jump: true,
                ..Input::default()
            },
        );
        high = high.max(p.state().position[1]);
    }
    assert_eq!(high, 1.);
    assert!(p.state().grounded);
}

#[test]
fn slide_along_thin_walls_and_replay_at_distant_coordinates() {
    for origin in [0., -1.7e10, 1.7e10] {
        let scene = &[
            Collider::solid([origin - 10., -1., -50.], [origin + 20., 0., 50.]),
            Collider::solid([origin + 5., 0., -50.], [origin + 5.001, 30., 50.]),
        ][..];
        let mut p = Player::spawn(scene, [origin, 0., 0.]).unwrap();
        let input = Input {
            sprint: true,
            ..walk([1., 1.])
        };
        let s = advance(scene, &mut p, 120, input);
        assert_eq!(s.position[0], origin + 5. - RADIUS);
        assert!(s.position[2] > 15.);
        assert_eq!(s.velocity[0], 0.);
        assert!(s.grounded);
    }
}

#[test]
fn step_up_and_down_but_respect_overhangs_and_high_walls() {
    let step = Collider::solid([4., 0., -3.], [8., STEP_HEIGHT, 3.]);
    let scene = &[FLOOR, step][..];
    let mut p = Player::spawn(scene, [0.; 3]).unwrap();
    let mut heights = Vec::new();
    for _ in 0..110 {
        p.step(scene, walk([1., 0.]));
        assert!(p.state().grounded);
        heights.push(p.state().position[1]);
    }
    assert!(heights.contains(&STEP_HEIGHT));
    assert_eq!(heights.last(), Some(&0.));
    let roof = Collider::solid([-2., HEIGHT + 0.5, -3.], [2., HEIGHT + 1., 3.]);
    let tall = Collider::solid(step.min, [8., STEP_HEIGHT + 0.01, 3.]);
    for scene in [vec![FLOOR, step, roof], vec![FLOOR, tall]] {
        let mut p = Player::spawn(&scene[..], [0.; 3]).unwrap();
        let s = advance(&scene, &mut p, 100, walk([1., 0.]));
        assert_eq!(s.position, [4. - RADIUS, 0., 0.]);
    }
}

#[test]
fn jump_onto_an_obstacle_then_fall_and_land() {
    let scene = &[FLOOR, Collider::solid([5., 0., -3.], [9., 3., 3.])][..];
    let mut p = Player::spawn(scene, [0.; 3]).unwrap();
    let mut input = walk([1., 0.]);
    // Take a short running start before the three-stud rise.
    advance(scene, &mut p, 10, input);
    input.jump = true;
    let s = advance(scene, &mut p, 60, input);
    assert_eq!(s.position[1], 3.);
    assert!(s.grounded);
    let s = advance(scene, &mut p, 60, input);
    assert_eq!(s.position[1], 0.);
    assert!(s.grounded);
}

#[test]
fn walking_off_land_into_water_only_teleports_once() {
    let scene = &[
        Collider::solid([-5., -1., -4.], [5., 2., 4.]),
        Collider::water([5., -1., -4.], [20., 0., 4.]),
    ][..];
    let start = [0., 2., 0.];
    let mut p = Player::spawn(scene, start).unwrap();
    for _ in 0..120 {
        p.step(scene, walk([1., 0.]));
        if p.state().respawns > 0 {
            break;
        }
    }
    let s = p.state();
    assert_eq!(s.respawns, 1);
    assert_eq!(s.position, start);
    assert!(s.distance < WALK_SPEED * 120. * DT);
    assert!(s.grounded);
    assert_eq!(advance(scene, &mut p, 60, Input::default()), s);
}

#[test]
fn turning_from_a_diagonal_cannot_exceed_the_speed_limit() {
    let scene = &[FLOOR][..];
    let mut p = Player::spawn(scene, [0.; 3]).unwrap();
    advance(scene, &mut p, 60, walk([1., 1.]));
    for _ in 0..10 {
        p.step(scene, walk([1., 0.]));
        let [vx, _, vz] = p.state().velocity;
        assert!(vx.hypot(vz) <= WALK_SPEED + 1e-8);
    }
}

#[test]
fn jump_grace_and_landing_buffer_expire_after_a_few_ticks() {
    let ledge = Collider::solid([-10., -1., -5.], [0., 0., 5.]);
    let low = Collider::solid([0., -7., -5.], [25., -6., 5.]);
    let scene = &[ledge, low][..];
    let mut p = Player::spawn(scene, [-2., 0., 0.]).unwrap();
    let forward = walk([1., 0.]);
    let jump = Input {
        jump: true,
        ..forward
    };
    let mut fall = vec![];
    for _ in 0..100 {
        p.step(scene, forward);
        if !p.state().grounded {
            fall.push(p.clone());
        } else if !fall.is_empty() {
            break;
        }
    }
    assert!(fall.len() > 15);
    let mut early = fall[1].clone();
    early.step(scene, jump);
    assert!(early.state().velocity[1] > 0.);
    let mut late = fall[6].clone();
    late.step(scene, jump);
    assert!(late.state().velocity[1] < 0.);
    for (before_landing, launches) in [(2, true), (8, false)] {
        let mut p = fall[fall.len() - before_landing].clone();
        p.step(scene, jump);
        let state = advance(scene, &mut p, before_landing, forward);
        assert_eq!(state.velocity[1] > 0., launches);
    }
}
