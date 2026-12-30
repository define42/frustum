use frustum_physics::{
    Collider, Input, Player, Scene, State, FLOAT_DEPTH, HEIGHT, RADIUS, SWIM_SPEED,
};

const BANK_HEIGHT: f64 = 4. / 3.;

struct Pool {
    boxes: Vec<Collider>,
    flow: [f64; 2],
}

impl Scene for Pool {
    fn visit(&self, _: [f64; 2], _: [f64; 2], emit: &mut dyn FnMut(Collider)) {
        self.boxes.iter().copied().for_each(emit);
    }

    fn current(&self, _: [f64; 2]) -> [f64; 2] {
        self.flow
    }
}

impl Pool {
    fn new(depth: f64) -> Self {
        Self {
            boxes: vec![
                Collider::solid([-20., -depth - 1., -40.], [0., BANK_HEIGHT, 40.]),
                Collider::water([0., -depth, -40.], [48., 0., 40.]),
                Collider::solid([0., -depth - 1., -40.], [48., -depth, 40.]),
            ],
            flow: [0.; 2],
        }
    }

    fn tick(&self, p: &mut Player, ticks: usize, input: Input) -> State {
        for _ in 0..ticks {
            p.step(self, input);
            assert!(p.has_clearance(self));
            assert_eq!(p.state().respawns, 0);
        }
        p.state()
    }

    fn enter(&self) -> Player {
        let mut p = Player::spawn(self, [-4., self.boxes[0].max[1], 0.]).unwrap();
        let s = self.tick(&mut p, 120, walk(1.));
        assert!(s.position[0] > 4.);
        self.tick(&mut p, 120, Input::default());
        p
    }
}

fn walk(x: f64) -> Input {
    Input {
        movement: [x, 0.],
        ..Input::default()
    }
}

#[test]
fn wade_or_swim_across_water_and_climb_back_onto_a_full_brick_bank() {
    for depth in [1., FLOAT_DEPTH, 12.] {
        let mut pool = Pool::new(depth);
        let mut p = pool.enter();
        let state = p.state();
        assert_eq!(state.grounded, depth <= FLOAT_DEPTH);
        assert!((state.position[1] + depth.min(FLOAT_DEPTH)).abs() < 0.001);
        assert!(Player::spawn(&pool, [10., -depth, 0.]).is_err());
        pool.flow = [0., 1.5];
        let drifted = pool.tick(&mut p, 60, Input::default());
        if state.grounded {
            assert_eq!(drifted.position, state.position);
        } else {
            assert!(drifted.position[2] > 1.);
        }
        let dry = pool.tick(&mut p, 180, walk(-1.));
        assert!(dry.grounded && dry.position[0] < -RADIUS);
        assert_eq!(dry.position[1], BANK_HEIGHT);
        assert_eq!(dry.velocity[2], 0.);
    }
}

#[test]
fn the_higher_dry_step_does_not_raise_the_automatic_climb_out_of_water() {
    for depth in [1., 12.] {
        let mut pool = Pool::new(depth);
        pool.boxes[0].max[1] = 5. / 3.;
        let mut p = pool.enter();
        let stopped = pool.tick(&mut p, 180, walk(-1.));
        assert_eq!(stopped.position[0], RADIUS);
        assert!(stopped.position[1] < 0.);
    }
}

#[test]
fn dive_to_the_bed_and_float_or_swim_up_without_a_jump() {
    let pool = Pool::new(12.);
    let mut p = pool.enter();
    let dive = Input {
        sprint: true,
        ..Input::default()
    };
    let rise = Input {
        jump: true,
        ..Input::default()
    };
    let bottom = pool.tick(&mut p, 120, dive);
    assert!(bottom.grounded);
    assert_eq!(bottom.position[1], -12.);
    assert_eq!(bottom.velocity[1], 0.);
    let float = pool.tick(&mut p.clone(), 60, Input::default());
    let ascent = pool.tick(&mut p, 60, rise);
    assert!(!ascent.grounded);
    assert!(ascent.position[1] > float.position[1] + 2.);
    assert!(ascent.velocity[1] <= SWIM_SPEED);
    let at_surface = pool.tick(&mut p, 150, rise);
    assert!((at_surface.position[1] + FLOAT_DEPTH).abs() < 0.001);
}

#[test]
fn current_moves_swimmers_downstream_but_they_can_swim_against_it() {
    let mut pool = Pool::new(20.);
    let mut p = pool.enter();
    pool.flow = [0., 2.5];
    let drifted = pool.tick(&mut p, 120, Input::default());
    assert_eq!(drifted.velocity[2], 2.5);
    assert!(drifted.position[2] > 4.5);
    let upstream = pool.tick(
        &mut p,
        120,
        Input {
            movement: [0., -1.],
            ..Input::default()
        },
    );
    assert!(upstream.position[2] < 0.);
    assert_eq!(upstream.velocity[2], 2.5 - SWIM_SPEED);
}

#[test]
fn ceiling_blocks_buoyancy_and_climbing_out_under_an_overhang() {
    let mut pool = Pool::new(12.);
    let mut p = pool.enter();
    pool.boxes
        .push(Collider::solid([0., 2., -10.], [3., 3., 10.]));
    let stopped = pool.tick(&mut p, 180, walk(-1.));
    assert_eq!(stopped.position[0], RADIUS);
    assert!(stopped.position[1] < 0.);

    let dive = Input {
        sprint: true,
        ..Input::default()
    };
    pool.tick(&mut p, 120, dive);
    pool.boxes
        .push(Collider::solid([0., -2., -10.], [3., -1., 10.]));
    let trapped = pool.tick(&mut p, 120, Input::default());
    assert_eq!(trapped.position[1], -2. - HEIGHT);
    assert_eq!(trapped.velocity[1], 0.);
    let free = pool.tick(&mut p, 180, walk(1.));
    assert!((free.position[1] + FLOAT_DEPTH).abs() < 0.001);
}

#[test]
fn diving_beyond_the_dry_fall_limit_is_safe() {
    let pool = Pool::new(72.);
    let mut p = pool.enter();
    let dive = Input {
        sprint: true,
        ..Input::default()
    };
    let bottom = pool.tick(&mut p, 780, dive);
    assert_eq!(bottom.position[1], -72.);
    assert!(bottom.grounded);
    let back = pool.tick(&mut p, 1540, Input::default());
    assert!((back.position[1] + FLOAT_DEPTH).abs() < 0.001);
}

#[test]
fn jump_in_shallows_or_pull_onto_a_taller_bank_once_at_the_surface() {
    for depth in [1., 15.] {
        let mut pool = Pool::new(depth);
        pool.boxes[0].max[1] = 10. / 3.;
        let mut p = pool.enter();
        let jump = Input {
            jump: true,
            ..Input::default()
        };
        let launch = pool.tick(&mut p, 1, jump);
        if depth == 1. {
            assert!(launch.velocity[1] > SWIM_SPEED);
        } else {
            assert!(launch.velocity[1].abs() < 0.001);
        }

        let blocked = pool.tick(&mut p, 160, walk(-1.));
        assert_eq!(blocked.position[0], RADIUS);
        let climb = Input {
            jump: true,
            ..walk(-1.)
        };
        let landed = pool.tick(&mut p, 60, climb);
        assert!(landed.position[0] < -RADIUS);
        assert!(landed.grounded);
        assert_eq!(landed.position[1], 10. / 3.);
    }
}

#[test]
fn a_surface_climb_cannot_pass_through_a_thin_roof() {
    let mut pool = Pool::new(12.);
    pool.boxes[0].max[1] = 10. / 3.;
    let mut p = pool.enter();
    pool.boxes
        .push(Collider::solid([0., 2., -10.], [3., 2.25, 10.]));
    let climb = Input {
        jump: true,
        ..walk(-1.)
    };
    let stopped = pool.tick(&mut p, 180, climb);
    assert_eq!(stopped.position[0], RADIUS);
    assert!(stopped.position[1] < 0.);
}
