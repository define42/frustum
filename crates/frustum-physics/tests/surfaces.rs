use frustum_physics::{Collider, Input, Player};

fn floor(lo: f64, hi: f64, y: f64, rate: u16) -> Collider {
    let mut c = Collider::solid([lo, -1., -5.], [hi, y, 5.]);
    c.damage_per_second = rate;
    c
}

#[test]
fn only_the_highest_contact_damages_once_per_tick_and_health_recovers() {
    let hot = floor(0., 20., 0., 60);
    let scene = &[floor(-20., 0., 0., 0), hot, hot][..];
    let mut p = Player::spawn(scene, [-2., 0., 0.]).unwrap();
    let walk = |x| Input {
        movement: [x, 0.],
        ..Input::default()
    };
    for _ in 0..22 {
        p.step(scene, walk(1.));
    }
    let hp = p.state().health;
    assert!(p.state().damage_per_second == 60 && hp < 100);
    p.step(scene, Input::default());
    assert_eq!(p.state().health, hp - 1);
    p.step(
        scene,
        Input {
            jump: true,
            ..walk(-1.)
        },
    );
    assert!(!p.state().grounded && p.state().damage_per_second == 0);
    assert_eq!(p.state().health, hp - 1);
    for _ in 0..55 {
        p.step(scene, walk(-1.));
    }
    assert!(p.state().grounded && p.state().damage_per_second == 0);
    let hp = p.state().health;
    let mut mirror = Player::from_snapshot(p.state(), p.controller_state());
    for i in 0..400 {
        p.step(scene, Input::default());
        mirror.step(scene, Input::default());
        assert_eq!(mirror.state(), p.state());
        if i < 50 {
            assert_eq!(p.state().health, hp);
        }
    }
    assert_eq!(p.state().health, 100);
    let bridge = &[hot, floor(1., 10., 1., 0)][..];
    let mut p = Player::spawn(bridge, [4., 1., 0.]).unwrap();
    for _ in 0..120 {
        p.step(bridge, Input::default());
    }
    assert_eq!(p.state().health, 100);
}
