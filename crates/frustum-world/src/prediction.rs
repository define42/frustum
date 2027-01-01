//! Local browser prediction. The server simulates on its own clock and only
//! acknowledges a label and how many ticks of that held input it consumed.
use frustum_physics::{ControllerState, Input, Player, Scene, State};
use serde::Deserialize;
use std::collections::VecDeque;

const WINDOW: usize = 24; // 400 ms at 60 Hz. Never run away on a stalled socket.

#[derive(Deserialize)]
pub(crate) struct Snapshot {
    state: State,
    controller: ControllerState,
    seq: u32,
    held: u32,
}

struct Tick {
    seq: u32,
    held: u32,
    input: Input,
}

pub(crate) struct Predictor {
    player: Player,
    pending: VecDeque<Tick>,
    seq: u32,
    held: u32,
    // A snapshot can cover part of the next render frame during a stall.
    covered: u32,
    // Corrections affect the display only, never the next collision query.
    offset: [f64; 3],
}

impl Predictor {
    pub fn respawn_position(&self) -> [f64; 3] {
        self.player.respawn_position()
    }

    pub fn new(snapshot: Snapshot) -> Self {
        Self {
            player: Player::from_snapshot(snapshot.state, snapshot.controller),
            pending: VecDeque::with_capacity(WINDOW),
            seq: snapshot.seq,
            held: snapshot.held,
            covered: 0,
            offset: [0.; 3],
        }
    }

    pub fn reconcile(&mut self, scene: &(impl Scene + ?Sized), snapshot: Snapshot, edited: bool) {
        let before = self.display();
        if before.respawns != snapshot.state.respawns {
            *self = Self::new(snapshot);
            return;
        }

        // A held key can span many snapshots. Retire only the prefix actually
        // simulated, even when the network coalesces input changes or frames.
        while self.pending.front().is_some_and(|t| {
            t.seq < snapshot.seq || (t.seq == snapshot.seq && t.held <= snapshot.held)
        }) {
            self.pending.pop_front();
        }
        // A heartbeat can be sent while animation frames are suspended.
        if self.seq < snapshot.seq {
            self.seq = snapshot.seq;
            self.held = 0;
        }
        if self.seq == snapshot.seq {
            self.covered = self
                .covered
                .saturating_add(snapshot.held.saturating_sub(self.held));
            self.held = self.held.max(snapshot.held);
            // A slightly slower server clock must not fill the replay queue
            // with identical idle frames, delaying the next press.
            if snapshot.state.grounded
                && snapshot.state.velocity == [0.; 3]
                && self
                    .pending
                    .back()
                    .is_some_and(|t| t.input == Input::default())
            {
                self.pending.clear();
                self.held = snapshot.held;
            }
        }
        self.player = Player::from_snapshot(snapshot.state, snapshot.controller);
        for tick in &self.pending {
            self.player.step(scene, tick.input);
        }

        let after = self.player.state();
        let delta: [f64; 3] = std::array::from_fn(|i| before.position[i] - after.position[i]);
        self.offset = if edited || delta.iter().map(|d| d * d).sum::<f64>() > 1. {
            [0.; 3]
        } else {
            // Keep the soles on the actual floor. Never ease through steps.
            [
                delta[0],
                if after.grounded { 0. } else { delta[1] },
                delta[2],
            ]
        };
    }

    pub fn advance(
        &mut self,
        scene: &(impl Scene + ?Sized),
        seq: u32,
        input: Input,
        ticks: u32,
    ) -> State {
        let changed = seq != self.seq;
        if changed {
            self.seq = seq;
            self.held = 0;
        }
        let covered = std::mem::take(&mut self.covered);
        // Keep at least one tick for a new button edge, even if an earlier
        // command has already covered the entire elapsed frame.
        let steps = ticks
            .saturating_sub(covered)
            .max(u32::from(changed && ticks > 0));
        for _ in 0..steps {
            if self.pending.len() == WINDOW {
                break;
            }
            self.held = self.held.saturating_add(1);
            self.pending.push_back(Tick {
                seq,
                held: self.held,
                input,
            });
            self.player.step(scene, input);
        }
        let decay = 0.75_f64.powi(ticks as i32);
        for d in &mut self.offset {
            *d = if d.abs() < 0.0001 { 0. } else { *d * decay };
        }
        if self.player.state().grounded {
            self.offset[1] = 0.;
        }
        self.display()
    }

    fn display(&self) -> State {
        let mut state = self.player.state();
        for (x, correction) in state.position.iter_mut().zip(self.offset) {
            *x += correction;
        }
        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_physics::Collider;

    const FLOOR: [Collider; 1] = [Collider::solid([-100., -1., -8.], [100., 0., 8.])];
    const WALK: Input = Input {
        movement: [1., 0.],
        jump: false,
        sprint: false,
    };

    fn sample(server: &Player, seq: u32, held: u32) -> Snapshot {
        Snapshot {
            state: server.state(),
            controller: server.controller_state(),
            seq,
            held,
        }
    }

    #[test]
    fn held_input_and_a_release_are_replayed_once_after_delayed_snapshots() {
        let mut server = Player::spawn(&FLOOR[..], [0.; 3]).unwrap();
        let mut client = Predictor::new(sample(&server, 0, 0));
        let first = client.advance(&FLOOR[..], 1, WALK, 9);
        assert!(first.position[0] > 0. && server.state().position[0] == 0.);
        let stopped = client.advance(&FLOOR[..], 2, Input::default(), 4);
        for tick in 1..=9 {
            server.step(&FLOOR[..], WALK);
            if tick % 3 == 0 {
                client.reconcile(&FLOOR[..], sample(&server, 1, tick), false);
                assert_eq!(client.display(), stopped);
                assert_eq!(client.pending.len(), 13 - tick as usize);
            }
        }
        for _ in 0..4 {
            server.step(&FLOOR[..], Input::default());
        }
        client.reconcile(&FLOOR[..], sample(&server, 2, 4), false);
        assert!(client.pending.is_empty());
        assert_eq!(client.display(), server.state());
    }

    #[test]
    fn slow_frames_do_not_repeat_server_ticks_across_a_heartbeat() {
        let run = Input {
            sprint: true,
            ..WALK
        };
        let mut server = Player::spawn(&FLOOR[..], [0.; 3]).unwrap();
        let mut client = Predictor::new(sample(&server, 0, 0));
        client.advance(&FLOOR[..], 1, run, 12);
        for _ in 0..12 {
            server.step(&FLOOR[..], run);
        }
        client.reconcile(&FLOOR[..], sample(&server, 1, 12), false);
        // Nine server ticks pass without a render. A heartbeat changes
        // the input label after the first three of them.
        for (seq, held) in [(1, 15), (2, 3), (2, 6)] {
            for _ in 0..3 {
                server.step(&FLOOR[..], run);
            }
            client.reconcile(&FLOOR[..], sample(&server, seq, held), false);
        }
        let frame = client.advance(&FLOOR[..], 2, run, 9);
        assert_eq!(client.player.state(), server.state());
        // The small remaining visual easing must never lead the server here.
        assert!((0.0..0.06).contains(&(server.state().position[0] - frame.position[0])));
        assert!(client.pending.is_empty());
        server.step(&FLOOR[..], run);
        client.advance(&FLOOR[..], 2, run, 1);
        assert_eq!(client.player.state(), server.state());
    }

    #[test]
    fn waiting_at_rest_does_not_consume_the_budget_for_a_jump() {
        let mut server = Player::spawn(&FLOOR[..], [0.; 3]).unwrap();
        let mut client = Predictor::new(sample(&server, 0, 0));
        for tick in 1..=35 {
            client.advance(&FLOOR[..], 1, Input::default(), 4);
            for _ in 0..3 {
                server.step(&FLOOR[..], Input::default());
            }
            client.reconcile(&FLOOR[..], sample(&server, 1, 3 * tick), false);
        }
        assert!(client.pending.is_empty());
        let jump = Input {
            jump: true,
            ..Input::default()
        };
        assert!(!client.advance(&FLOOR[..], 2, jump, 1).grounded);
    }

    #[test]
    fn closing_a_door_replays_pending_steps_against_the_new_wall_immediately() {
        let server = Player::spawn(&FLOOR[..], [0.; 3]).unwrap();
        let mut client = Predictor::new(sample(&server, 0, 0));
        let walking = client.advance(&FLOOR[..], 1, WALK, 9);
        let closed = [FLOOR[0], Collider::solid([1.5, 0., -3.], [2., 8., 3.])];
        assert!((0.5..1.5).contains(&walking.position[0]));
        client.reconcile(&closed[..], sample(&server, 0, 1), true);
        let stopped = client.display();
        assert_eq!(stopped.position[0], 0.5);
        assert_eq!(stopped.velocity[0], 0.);
        assert_eq!(client.advance(&closed[..], 1, WALK, 3), stopped);
    }

    #[test]
    fn snapshot_preserves_jump_held_through_landing() {
        let jump = Input {
            jump: true,
            ..Input::default()
        };
        let mut server = Player::spawn(&FLOOR[..], [0.; 3]).unwrap();
        for _ in 0..40 {
            server.step(&FLOOR[..], jump);
        }
        let mut client = Predictor::new(sample(&server, 5, 40));
        let landing = client.advance(&FLOOR[..], 5, jump, 10);
        assert!(landing.grounded);
        for _ in 0..10 {
            server.step(&FLOOR[..], jump);
        }
        assert_eq!(landing, server.state());
        client.reconcile(&FLOOR[..], sample(&server, 5, 50), false);
        assert!(client.pending.is_empty());
    }

    #[test]
    fn outages_are_bounded_and_respawns_discard_pending_ticks() {
        let mut server = Player::spawn(&FLOOR[..], [0.; 3]).unwrap();
        let mut client = Predictor::new(sample(&server, 0, 0));
        let frozen = client.advance(&FLOOR[..], 1, WALK, WINDOW as u32);
        assert_eq!(client.advance(&FLOOR[..], 1, WALK, 60), frozen);
        server.respawn();
        client.reconcile(&FLOOR[..], sample(&server, 1, 1), false);
        assert!(client.pending.is_empty());
        assert_eq!(client.display(), server.state());
        assert_eq!(client.respawn_position(), server.state().position);
    }
}
