//! LAN discovery over UDP broadcast, plus host-run duels and knockout tournaments.
use serde::{Deserialize, Serialize};
use simulation::{Input, World, DT, MATCH_SECONDS};
use std::{collections::HashMap, net::{Ipv4Addr, SocketAddr, UdpSocket}, time::{Instant, SystemTime, UNIX_EPOCH}};

const PORT: u16 = 47777;

#[derive(Clone, Serialize, Deserialize)]
pub struct Seat { pub id: u64, pub name: String, pub elo: i32 }
#[derive(Clone, Serialize, Deserialize)]
pub struct Tie { pub a: usize, pub b: usize, pub score: [u32; 2], pub minute: u32, pub winner: Option<usize> }
/// Ties are stored round by round: 4 + 2 + 1 for a tournament, 1 for a duel.
#[derive(Clone, Serialize, Deserialize)]
pub struct Board { pub serial: u64, pub seats: Vec<Seat>, pub ties: Vec<Tie> }

impl Board {
    pub fn champion(&self) -> Option<usize> {
        if self.ties.len() + 1 >= self.seats.len() { self.ties.last().and_then(|t| t.winner) } else { None }
    }
}

#[derive(Serialize, Deserialize)]
pub enum Msg {
    Hello { name: String, elo: i32 },
    Invite { tournament: bool },
    Accept,
    Decline,
    Input(Input),
    State { world: Box<World>, names: [String; 2] },
    Board(Board),
}

pub struct Peer { pub addr: SocketAddr, pub name: String, pub elo: i32, pub seen: Instant }

pub struct Net { socket: UdpSocket, pub id: u64, pub peers: HashMap<u64, Peer> }

impl Net {
    pub fn open() -> Option<Self> {
        // Several copies on one machine take consecutive ports.
        let socket = (PORT..PORT + 8).find_map(|p| UdpSocket::bind((Ipv4Addr::UNSPECIFIED, p)).ok())?;
        socket.set_nonblocking(true).ok()?;
        socket.set_broadcast(true).ok()?;
        let id = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_nanos() as u64 | 1;
        Some(Self { socket, id, peers: HashMap::new() })
    }

    pub fn beacon(&mut self, name: &str, elo: i32) {
        for port in PORT..PORT + 8 {
            for ip in [Ipv4Addr::BROADCAST, Ipv4Addr::LOCALHOST] {
                self.send_to(SocketAddr::from((ip, port)), &Msg::Hello { name: name.into(), elo });
            }
        }
        self.peers.retain(|_, p| p.seen.elapsed().as_secs() < 5);
    }

    fn send_to(&self, addr: SocketAddr, msg: &Msg) {
        if let Ok(bytes) = bincode::serialize(&(self.id, msg)) { let _ = self.socket.send_to(&bytes, addr); }
    }

    pub fn send(&self, to: u64, msg: &Msg) {
        if let Some(p) = self.peers.get(&to) { self.send_to(p.addr, msg); }
    }

    pub fn poll(&mut self) -> Vec<(u64, Msg)> {
        let mut out = Vec::new();
        let mut buf = vec![0; 65000];
        for _ in 0..256 {
            let Ok((n, addr)) = self.socket.recv_from(&mut buf) else { break };
            let Ok((id, msg)) = bincode::deserialize::<(u64, Msg)>(&buf[..n]) else { continue };
            if id == self.id { continue; }
            if let Msg::Hello { name, elo } = &msg {
                self.peers.insert(id, Peer { addr, name: name.chars().take(12).collect(), elo: *elo, seen: Instant::now() });
            } else {
                if let Some(p) = self.peers.get_mut(&id) { p.seen = Instant::now(); }
                out.push((id, msg));
            }
        }
        out
    }
}

/// Runs every match of the current round. Seats with id 0 are computer players.
pub struct Host { pub board: Board, pub worlds: Vec<World>, pub inputs: HashMap<u64, Input>, pause: f32 }

impl Host {
    pub fn new(mut seats: Vec<Seat>, tournament: bool) -> Self {
        let serial = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        if tournament {
            let bots = ["ACE", "BOLT", "CRUSH", "DASH", "ECHO", "FLASH", "GALE", "HAWK"];
            for name in bots.iter().take(8 - seats.len().min(8)) { seats.push(Seat { id: 0, name: format!("CPU {name}"), elo: 1000 }); }
            // Random draw.
            let mut r = serial;
            for i in (1..8).rev() {
                r = r.wrapping_mul(6364136223846793005).wrapping_add(1);
                seats.swap(i, (r >> 33) as usize % (i + 1));
            }
        }
        let n = seats.len() / 2;
        let mut host = Self { board: Board { serial, seats, ties: Vec::new() }, worlds: Vec::new(), inputs: HashMap::new(), pause: 0.0 };
        host.start_round((0..n * 2).collect());
        host
    }

    fn start_round(&mut self, players: Vec<usize>) {
        for pair in players.chunks(2) {
            let mut world = World::new(1);
            world.knockout = true;
            world.human = [self.board.seats[pair[0]].id != 0, self.board.seats[pair[1]].id != 0];
            self.worlds.push(world);
            self.board.ties.push(Tie { a: pair[0], b: pair[1], score: [0; 2], minute: 0, winner: None });
        }
    }

    /// Advance by one tick.
    pub fn tick(&mut self) {
        let mut live = false;
        for (tie, world) in self.board.ties.iter_mut().zip(&mut self.worlds) {
            if tie.winner.is_some() { continue; }
            live = true;
            let ids = [self.board.seats[tie.a].id, self.board.seats[tie.b].id];
            // Computer-only ties are fast-forwarded so nobody waits long.
            for _ in 0..if ids == [0, 0] { 20 } else { 1 } {
                world.step_both(ids.map(|id| self.inputs.get(&id).copied().unwrap_or_default()));
                if world.time > MATCH_SECONDS * 1.5 && !world.over {
                    world.over = true;
                    world.score[world.time as usize % 2] += 1; // coin toss after long extra time
                }
                if world.over { break; }
            }
            tie.score = world.score;
            tie.minute = world.clock() / 60;
            if world.over { tie.winner = Some(if world.score[0] >= world.score[1] { tie.a } else { tie.b }); }
        }
        // Button presses count once; held state stays.
        for i in self.inputs.values_mut() { (i.pass, i.shoot, i.switch, i.tackle, i.through, i.long) = Default::default(); }
        if !live && self.board.champion().is_none() && self.board.seats.len() == 8 {
            self.pause += DT;
            if self.pause > 8.0 {
                self.pause = 0.0;
                let played = self.board.ties.len();
                let round = if played == 4 { 4 } else { 2 };
                let winners = self.board.ties[played - round..].iter().filter_map(|t| t.winner).collect();
                self.start_round(winners);
            }
        }
    }

    pub fn input(&mut self, id: u64, new: Input) {
        let old = self.inputs.entry(id).or_default();
        let keep = *old;
        *old = new;
        old.pass |= keep.pass;
        old.shoot |= keep.shoot;
        old.switch |= keep.switch;
        old.tackle |= keep.tackle;
        old.through |= keep.through;
        old.long |= keep.long;
    }

    /// A player who left is replaced by the computer.
    pub fn drop_player(&mut self, id: u64) {
        for (i, seat) in self.board.seats.iter_mut().enumerate() {
            if seat.id != id { continue; }
            seat.id = 0;
            for (tie, w) in self.board.ties.iter().zip(&mut self.worlds) {
                if tie.a == i { w.human[0] = false; }
                if tie.b == i { w.human[1] = false; }
            }
        }
    }
}

/// Elo change for the player rated `me` (K = 32).
pub fn elo_change(me: i32, other: i32, won: bool) -> i32 {
    let expected = 1.0 / (1.0 + 10f32.powf((other - me) as f32 / 400.0));
    (32.0 * (won as i32 as f32 - expected)).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tournament_reaches_a_champion() {
        let mut host = Host::new(Vec::new(), true);
        for _ in 0..200_000 {
            host.tick();
            if host.board.champion().is_some() { break; }
        }
        assert_eq!(host.board.ties.len(), 7);
        assert!(host.board.champion().is_some());
    }
    #[test]
    fn elo_is_symmetric() { assert_eq!(elo_change(1000, 1000, true), -elo_change(1000, 1000, false)); }
}
