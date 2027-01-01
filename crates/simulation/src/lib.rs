//! Renderer-independent match simulation. Vec2 x = pitch length, y = pitch width.
use glam::{vec2, Vec2, Vec3};

pub const HALF_L: f32 = 52.5;
pub const HALF_W: f32 = 34.0;
pub const GOAL_HALF: f32 = 3.66;
pub const DT: f32 = 1.0 / 60.0;
/// Real seconds for a whole 90-minute match.
pub const MATCH_SECONDS: f32 = 300.0;

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize, Default)]
pub struct Input { pub dir: Vec2, pub sprint: bool, pub pass: bool, pub shoot: bool, pub switch: bool, pub tackle: bool, pub through: bool, pub long: bool, pub press: bool, pub power: f32, pub curl: f32 }

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Player { pub pos: Vec2, pub home: Vec2, pub face: Vec2, pub team: usize, pub yellows: u8, pub off: bool, pub cooldown: f32, pub anim: f32, pub moving: bool, pub kick_t: f32, pub slide_t: f32 }

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Restart { spot: Vec2, taker: usize, wait: f32, penalty: bool }

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct World {
    pub players: Vec<Player>,
    pub ball: Vec3,
    pub vel: Vec3,
    spin: f32,
    pub owner: Option<usize>,
    pub active: [usize; 2],
    pub human: [bool; 2],
    pub view: usize,
    pub knockout: bool,
    pub score: [u32; 2],
    pub time: f32,
    pub second_half: bool,
    pub over: bool,
    pub message: String,
    pub difficulty: usize,
    message_left: f32,
    restart: Option<Restart>,
    last_touch: usize,
    offside: u32,
}

impl World {
    pub fn new(difficulty: usize) -> Self {
        let shape = [(-50.0, 0.0), (-35.0, -22.0), (-38.0, -8.0), (-38.0, 8.0), (-35.0, 22.0),
            (-22.0, -14.0), (-25.0, 0.0), (-22.0, 14.0), (-8.0, -22.0), (-2.0, 0.0), (-8.0, 22.0)];
        let mut players = Vec::new();
        for team in 0..2 {
            let side = if team == 0 { 1.0 } else { -1.0 };
            for (x, y) in shape {
                let home = vec2(x * side, y);
                players.push(Player { pos: home, home, face: vec2(side, 0.0), team, yellows: 0, off: false, cooldown: 0.0, anim: 0.0, moving: false, kick_t: 0.0, slide_t: 0.0 });
            }
        }
        Self { players, ball: Vec3::new(0.0, 0.22, 0.0), vel: Vec3::ZERO, spin: 0.0, owner: None, active: [9, 20], human: [true, false], view: 0, knockout: false, score: [0; 2], time: 0.0,
            second_half: false, over: false, message: "KICK OFF".into(), difficulty, message_left: 2.0, restart: None, last_touch: 0, offside: 0 }
    }

    /// Match clock in football seconds (0 to 5400).
    pub fn clock(&self) -> u32 { (self.time / MATCH_SECONDS * 5400.0).min(5400.0) as u32 }

    /// Attacking direction along x.
    pub fn side(&self, team: usize) -> f32 {
        if (team == 0) != self.second_half { 1.0 } else { -1.0 }
    }

    fn say(&mut self, message: &'static str) {
        self.message = message.into();
        self.message_left = 2.0;
    }

    fn reset_positions(&mut self) {
        for p in &mut self.players {
            p.pos = p.home;
            p.cooldown = 0.0;
        }
        self.ball = Vec3::new(0.0, 0.22, 0.0);
        self.vel = Vec3::ZERO;
        self.owner = None;
        self.restart = None;
        self.offside = 0;
    }

    fn nearest(&self, team: usize, to: Vec2, skip: Option<usize>) -> usize {
        (0..22)
            .filter(|&i| self.players[i].team == team && !self.players[i].off && i % 11 != 0 && Some(i) != skip)
            .min_by(|&a, &b| self.players[a].pos.distance_squared(to).total_cmp(&self.players[b].pos.distance_squared(to)))
            .unwrap_or(team * 11)
    }

    fn set_piece(&mut self, team: usize, spot: Vec2, label: &'static str, penalty: bool, keeper: bool) {
        let taker = if keeper { team * 11 } else { self.nearest(team, spot, None) };
        self.restart = Some(Restart { spot, taker, wait: 1.5, penalty });
        self.owner = None;
        self.offside = 0;
        self.vel = Vec3::ZERO;
        self.ball = Vec3::new(spot.x, 0.22, spot.y);
        self.active[team] = taker;
        self.say(label);
    }

    fn kick(&mut self, i: usize, dir: Vec2, speed: f32, lift: f32) {
        self.vel = Vec3::new(dir.x * speed, lift, dir.y * speed);
        self.players[i].cooldown = 0.5;
        self.players[i].kick_t = 0.3;
        self.spin = 0.0;
        self.last_touch = self.players[i].team;
        self.owner = None;
    }

    /// Teammates who are offside at the moment `i` plays the ball.
    fn offside_mask(&self, i: usize) -> u32 {
        let team = self.players[i].team;
        let s = self.side(team);
        let mut defenders: Vec<f32> = self.players.iter().filter(|p| p.team != team && !p.off).map(|p| p.pos.x * s).collect();
        defenders.sort_by(|a, b| b.total_cmp(a));
        let line = defenders.get(1).copied().unwrap_or(HALF_L).max(self.ball.x * s).max(0.0);
        (0..22).filter(|&j| j != i && self.players[j].team == team && self.players[j].pos.x * s > line)
            .fold(0, |mask, j| mask | 1 << j)
    }

    fn pass(&mut self, i: usize) {
        let p = &self.players[i];
        let (from, face, team) = (p.pos, p.face, p.team);
        let cost = |j: usize| {
            let d = self.players[j].pos - from;
            d.length() * (2.0 - d.normalize_or_zero().dot(face))
        };
        let target = (0..22)
            .filter(|&j| j != i && self.players[j].team == team && !self.players[j].off)
            .min_by(|&a, &b| cost(a).total_cmp(&cost(b)));
        if let Some(j) = target {
            let d = self.players[j].pos - from;
            self.offside = self.offside_mask(i);
            self.kick(i, d.normalize_or_zero(), (d.length() * 0.9 + 6.0).min(28.0), 0.5);
            self.active[team] = j;
        }
    }

    fn shoot(&mut self, i: usize, z: f32) {
        let goal = vec2(HALF_L * self.side(self.players[i].team), z);
        let dir = (goal - self.players[i].pos).normalize_or_zero();
        self.kick(i, dir, 29.0, 3.0);
    }

    /// Lofted or through ball to the most advanced teammate in the chosen direction.
    fn forward_pass(&mut self, i: usize, aim: Vec2, lofted: bool) {
        let team = self.players[i].team;
        let (from, s) = (self.players[i].pos, self.side(team));
        let aim = aim.try_normalize().unwrap_or(vec2(s, 0.0));
        let lead = vec2(s * if lofted { 3.0 } else { 9.0 }, 0.0);
        let score = |j: usize| { let d = self.players[j].pos - from; d.normalize_or_zero().dot(aim) * 40.0 - (d.length() - if lofted { 35.0 } else { 18.0 }).abs() };
        let Some(j) = (0..22).filter(|&j| j != i && self.players[j].team == team && !self.players[j].off).max_by(|&a, &b| score(a).total_cmp(&score(b))) else { return };
        let d = self.players[j].pos + lead - from;
        self.offside = self.offside_mask(i);
        if lofted { self.kick(i, d.normalize_or_zero(), (d.length() / 1.6).min(30.0), 8.0); }
        else { self.kick(i, d.normalize_or_zero(), (d.length() * 0.9 + 7.0).min(30.0), 0.3); }
        self.active[team] = j;
    }

    fn slide(&mut self, t: usize) {
        let p = &mut self.players[self.active[t]];
        if p.slide_t <= 0.0 && p.cooldown <= 0.0 { p.slide_t = 0.55; }
    }

    fn tackle(&mut self, t: usize) {
        let Some(o) = self.owner else { return };
        let a = self.active[t];
        let (victim, face) = (self.players[o].pos, self.players[o].face);
        let from = self.players[a].pos - victim;
        if self.players[o].team == t || self.players[a].cooldown > 0.0 || from.length() > 2.2 { return; }
        self.players[a].cooldown = 0.8;
        if from.normalize_or_zero().dot(face) > -0.5 {
            self.players[o].cooldown = 0.8;
            self.owner = Some(a);
            return;
        }
        // Tackle from behind: foul.
        self.players[a].yellows += 1;
        let red = self.players[a].yellows > 1;
        if red {
            self.players[a].off = true;
            self.players[a].pos = vec2(0.0, -HALF_W - 6.0);
        }
        let attack = self.side(1 - t);
        let in_box = victim.x * attack > HALF_L - 16.5 && victim.y.abs() < 20.16;
        let spot = if in_box { vec2(attack * (HALF_L - 11.0), 0.0) } else { victim };
        let label = if red { "RED CARD" } else if in_box { "PENALTY" } else { "FOUL YELLOW CARD" };
        self.set_piece(1 - t, spot, label, in_box, false);
    }

    fn run_restart(&mut self, r: Restart, inputs: [Input; 2]) {
        let team = self.players[r.taker].team;
        self.players[r.taker].pos = r.spot;
        for p in &mut self.players {
            let d = p.pos - r.spot;
            if p.team != team && !p.off && d.length() < 9.15 {
                p.pos = r.spot + d.try_normalize().unwrap_or(Vec2::X) * 9.15;
            }
        }
        let wait = r.wait - DT;
        let input = inputs[team];
        let human = self.human[team];
        if wait > 0.0 || (human && !input.pass && !input.shoot && !input.long && !input.through) {
            self.restart = Some(Restart { wait, ..r });
            return;
        }
        self.restart = None;
        if r.penalty {
            let z = if human { input.dir.y * 3.2 } else if self.time as u32 % 2 == 0 { 3.0 } else { -3.0 };
            self.shoot(r.taker, z);
        } else if human && input.shoot {
            self.shoot(r.taker, input.dir.y * 3.0);
        } else {
            if human && input.long { self.forward_pass(r.taker, input.dir, true); } else { self.pass(r.taker); }
            self.offside = 0;
        }
    }

    pub fn step(&mut self, input: Input) { self.step_both([input, Input::default()]); }

    pub fn step_both(&mut self, inputs: [Input; 2]) {
        if self.over { return; }
        self.time += DT;
        self.message_left -= DT;
        if self.message_left <= 0.0 { self.message.clear(); }
        if self.time >= MATCH_SECONDS && !(self.knockout && self.score[0] == self.score[1]) {
            self.over = true;
            self.message = "FULL TIME".into();
            return;
        }
        if !self.second_half && self.time >= MATCH_SECONDS / 2.0 {
            self.second_half = true;
            for p in &mut self.players {
                p.home.x = -p.home.x;
                p.face.x = -p.face.x;
            }
            self.reset_positions();
            self.say("HALF TIME");
        }
        if let Some(r) = self.restart {
            self.run_restart(r, inputs);
            return;
        }

        let ball = vec2(self.ball.x, self.ball.z);
        for t in 0..2 {
            if inputs[t].switch { self.active[t] = self.nearest(t, ball, Some(self.active[t])); }
            if self.players[self.active[t]].off { self.active[t] = self.nearest(t, ball, None); }
        }
        let chasers = [self.nearest(0, ball, None), self.nearest(1, ball, None)];
        let rival = [4.6, 5.2, 5.8][self.difficulty];

        for i in 0..22 {
            let p = &self.players[i];
            if p.off { continue; }
            let team = p.team;
            let (dir, speed) = if self.human[team] && i == self.active[team] {
                let input = inputs[team];
                let chase = input.press && self.owner.is_some_and(|o| self.players[o].team != team);
                let dir = if p.slide_t > 0.0 { p.face } else if chase { (ball - p.pos).normalize_or_zero() } else { input.dir.normalize_or_zero() };
                (dir, if p.slide_t > 0.0 { 10.0 * p.slide_t / 0.55 } else if input.sprint { 8.5 } else { 6.0 })
            } else {
                let side = self.side(p.team);
                let target = if i % 11 == 0 {
                    vec2(p.home.x, ball.y.clamp(-GOAL_HALF, GOAL_HALF))
                } else if self.owner == Some(i) {
                    vec2(HALF_L * side, 0.0)
                } else if i == chasers[p.team] {
                    ball
                } else {
                    p.home + vec2(ball.x * 0.5, ball.y * 0.25)
                };
                let d = target - p.pos;
                (if d.length() > 0.3 { d.normalize() } else { Vec2::ZERO }, if p.team == 1 { rival } else { 5.2 })
            };
            let p = &mut self.players[i];
            p.pos = (p.pos + dir * speed * DT).clamp(vec2(-HALF_L, -HALF_W), vec2(HALF_L, HALF_W));
            if dir != Vec2::ZERO { p.face = dir; }
            p.moving = dir != Vec2::ZERO;
            if p.moving { p.anim += speed * DT; }
            p.kick_t = (p.kick_t - DT).max(0.0);
            p.slide_t = (p.slide_t - DT).max(0.0);
            p.cooldown = (p.cooldown - DT).max(0.0);
        }

        for t in 0..2 {
            if !self.human[t] { continue; }
            let (input, i) = (inputs[t], self.active[t]);
            if input.long && self.owner.map_or(true, |o| self.players[o].team != t) { self.slide(t); }
            if input.tackle || self.players[i].slide_t > 0.0 { self.tackle(t); }
            let a = &self.players[i];
            if a.slide_t > 0.0 && self.owner.is_none() && self.ball.y < 0.8 && a.pos.distance(ball) < 1.5 {
                let face = a.face;
                self.kick(i, face, 14.0, 1.0);
            }
        }
        if self.restart.is_some() { return; }

        for i in 0..22 {
            let p = &self.players[i];
            let keeper = i % 11 == 0;
            let d = p.pos.distance(ball);
            if p.off || p.cooldown > 0.0 || self.ball.y > if keeper { 2.44 } else { 1.2 } || d > if keeper { 1.7 } else { 1.1 } { continue; }
            if let Some(o) = self.owner {
                let victim = &self.players[o];
                // Automatic challenges only succeed from the front or side.
                if victim.team == p.team || d + 0.25 > victim.pos.distance(ball) || (p.pos - victim.pos).dot(victim.face) < -0.3 { continue; }
                self.players[o].cooldown = 0.6;
            } else if self.offside & (1 << i) != 0 {
                let (team, spot) = (1 - p.team, p.pos);
                self.set_piece(team, spot, "OFFSIDE", false, false);
                return;
            }
            self.offside = 0;
            self.owner = Some(i);
            self.last_touch = self.players[i].team;
            self.active[self.players[i].team] = i;
        }

        if let Some(o) = self.owner {
            let (pos, face, team) = (self.players[o].pos, self.players[o].face, self.players[o].team);
            let at = pos + face * 0.8;
            self.ball = Vec3::new(at.x, 0.22, at.y);
            self.vel = Vec3::ZERO;
            let goal = vec2(HALF_L * self.side(team), 0.0);
            let input = inputs[team];
            if self.human[team] && o == self.active[team] {
                if input.shoot {
                    let target = vec2(HALF_L * self.side(team), input.dir.y * 3.2);
                    // Curl: start wide of the target and bend back. +1 bends towards screen top.
                    let c = -input.curl * self.side(team);
                    let dir = Vec2::from_angle(-c * 0.25).rotate((target - pos).normalize_or_zero());
                    self.kick(o, dir, 20.0 + 14.0 * input.power, 1.5 + 4.0 * input.power);
                    self.spin = c * 0.6;
                } else if input.pass { self.pass(o); }
                else if input.through { self.forward_pass(o, input.dir, false); }
                else if input.long { self.forward_pass(o, input.dir, true); }
            } else if o % 11 == 0 {
                self.pass(o);
            } else if pos.distance(goal) < 22.0 {
                let z = if self.time as u32 % 2 == 0 { 2.8 } else { -2.8 };
                self.shoot(o, z);
            } else if self.players.iter().any(|q| q.team != team && !q.off && q.pos.distance(pos) < 2.5) {
                self.pass(o);
            }
        } else {
            self.vel.y -= 9.81 * DT;
            let (vx, vz) = (self.vel.x, self.vel.z);
            self.vel.x -= vz * self.spin * DT;
            self.vel.z += vx * self.spin * DT;
            self.ball += self.vel * DT;
            if self.ball.y < 0.22 {
                self.ball.y = 0.22;
                self.vel.y = if self.vel.y < -1.5 { -self.vel.y * 0.55 } else { 0.0 };
                self.vel.x *= 0.99;
                self.vel.z *= 0.99;
            }
        }

        let (x, z) = (self.ball.x, self.ball.z);
        if x.abs() > HALF_L {
            let end = x.signum();
            let attackers = if self.side(0) == end { 0 } else { 1 };
            if z.abs() < GOAL_HALF && self.ball.y < 2.44 {
                self.score[attackers] += 1;
                self.reset_positions();
                self.set_piece(1 - attackers, Vec2::ZERO, "GOAL", false, false);
            } else if self.last_touch == attackers {
                self.set_piece(1 - attackers, vec2(end * (HALF_L - 5.5), 0.0), "GOAL KICK", false, true);
            } else {
                self.set_piece(attackers, vec2(end * (HALF_L - 0.5), z.signum() * (HALF_W - 0.5)), "CORNER", false, false);
            }
        } else if z.abs() > HALF_W {
            self.set_piece(1 - self.last_touch, vec2(x, z.signum() * HALF_W), "THROW IN", false, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn with_ball(input: Input) -> World {
        let mut w = World::new(1);
        let p = w.players[9].pos;
        w.ball = Vec3::new(p.x + 0.8, 0.22, p.y);
        w.owner = Some(9);
        w.step(input);
        w
    }
    #[test]
    fn every_kick_releases_the_ball() {
        let kicks = [Input { pass: true, ..Default::default() }, Input { through: true, ..Default::default() },
            Input { long: true, ..Default::default() }, Input { shoot: true, power: 1.0, ..Default::default() }];
        for k in kicks {
            let w = with_ball(k);
            assert!(w.owner.is_none() && w.vel.length() > 5.0);
        }
    }
    #[test]
    fn move_slide_and_switch() {
        let mut w = World::new(1);
        let start = w.players[9].pos;
        w.step(Input { dir: vec2(0.0, 1.0), ..Default::default() });
        assert!(w.players[9].pos.y > start.y);
        w.step(Input { long: true, ..Default::default() });
        assert!(w.players[w.active[0]].slide_t > 0.0);
        let before = w.active[0];
        w.step(Input { switch: true, ..Default::default() });
        assert_ne!(w.active[0], before);
    }
}
