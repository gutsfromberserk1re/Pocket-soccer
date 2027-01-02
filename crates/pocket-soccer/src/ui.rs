//! Menu screens, lobby, bracket and the online session flow.
use super::*;
use renderer::Widget;

const DARK: [u8; 3] = [14, 20, 38];
const BLUE: [u8; 3] = [30, 90, 200];
const GOLD: [u8; 3] = [200, 140, 0];
const GREEN: [u8; 3] = [25, 130, 70];
const RED: [u8; 3] = [170, 35, 40];

fn boxed(x: f32, y: f32, w: f32, h: f32, color: [u8; 3], text: impl Into<String>, size: f32) -> Widget {
    Widget { x, y, w, h, color, a: 0.94, text: text.into(), size, id: None }
}

impl App {
    fn go(&mut self, screen: Screen) {
        self.screen = screen;
        self.since = 0.0;
        self.selected = 0;
    }

    pub fn leave(&mut self) {
        self.host = None;
        self.host_id = 0;
        self.board = None;
        self.remote = None;
        self.world = None;
        self.invited.clear();
        self.go(Screen::Menu);
    }

    fn me(&self) -> u64 { self.net.as_ref().map_or(1, |n| n.id) }

    /// The match to draw and the two team tags.
    pub fn view(&self) -> (World, [String; 2]) {
        if let Some((w, names)) = &self.remote { return (w.clone(), [team_tag(&names[0]), team_tag(&names[1])]); }
        let w = self.world.clone().unwrap_or_else(|| World::new(1));
        (w, [team_tag(&self.name), "CPU".into()])
    }

    pub fn update(&mut self, input: Input) {
        self.since += DT;
        self.clock += DT;
        let beat = (self.clock * 60.0) as u32 % 60 == 0;
        let me = self.me();
        let messages = self.net.as_mut().map(|n| {
            if beat { n.beacon(&self.name, self.elo); }
            n.poll()
        }).unwrap_or_default();
        for (from, msg) in messages {
            match msg {
                Msg::Invite { tournament } if self.host_id == 0 && self.host.is_none() && self.screen != Screen::Playing => self.invite = Some((from, tournament)),
                Msg::Accept if self.invited.contains_key(&from) => {
                    self.invited.insert(from, true);
                    if !self.tournament { self.start_host(); }
                }
                Msg::Decline => { self.invited.remove(&from); self.notice = "INVITE DECLINED".into(); }
                Msg::Input(i) => if let Some(h) = &mut self.host { h.input(from, i); },
                Msg::State { world, names } if from == self.host_id => {
                    self.remote = Some((*world, names));
                    if self.screen != Screen::Playing && self.screen != Screen::Paused { self.go(Screen::Playing); }
                }
                Msg::Board(b) if from == self.host_id => self.board = Some(b),
                _ => {}
            }
        }
        if beat {
            if let Some(n) = &self.net {
                for (&id, &accepted) in &self.invited {
                    if !accepted && self.host.is_none() { n.send(id, &Msg::Invite { tournament: self.tournament }); }
                }
            }
        }
        if let Some(mut host) = self.host.take() {
            host.input(me, input);
            host.tick();
            if let Some(n) = &self.net {
                let gone: Vec<u64> = host.board.seats.iter().map(|s| s.id).filter(|&id| id != 0 && id != me && !n.peers.contains_key(&id)).collect();
                for id in gone { host.drop_player(id); }
            }
            self.remote = None;
            let tick = (self.clock * 60.0) as u32;
            for (tie, world) in host.board.ties.iter().zip(&host.worlds) {
                let names = [host.board.seats[tie.a].name.clone(), host.board.seats[tie.b].name.clone()];
                for (team, seat) in [tie.a, tie.b].into_iter().enumerate() {
                    let id = host.board.seats[seat].id;
                    // Live ties stream at 30 Hz; a finished one is no longer sent.
                    if id == 0 || tie.winner.is_some() { continue; }
                    let mut w = world.clone();
                    w.view = team;
                    if id == me { self.remote = Some((w, names.clone())); }
                    else if tick % 2 == 0 { if let Some(n) = &self.net { n.send(id, &Msg::State { world: Box::new(w), names: names.clone() }); } }
                }
            }
            if tick % 10 == 0 {
                if let Some(n) = &self.net { for s in &host.board.seats { n.send(s.id, &Msg::Board(host.board.clone())); } }
            }
            self.board = Some(host.board.clone());
            self.host = Some(host);
            if self.remote.is_some() && self.screen != Screen::Paused { if self.screen != Screen::Playing { self.go(Screen::Playing); } }
        } else if self.host_id != 0 {
            if let Some(n) = &self.net { n.send(self.host_id, &Msg::Input(input)); }
        } else if self.screen == Screen::Playing {
            if let Some(world) = &mut self.world {
                let before = (world.second_half, world.over);
                world.step(input);
                if !before.0 && world.second_half { let _ = self.ads.show(AdSlot::HalfTime); }
                if !before.1 && world.over { let _ = self.ads.show(AdSlot::FullTime); }
            }
        }
        self.settle();
        // A guest cannot continue once the host has gone.
        if self.host_id != 0 && self.net.as_ref().is_some_and(|n| !n.peers.contains_key(&self.host_id)) {
            self.leave();
            self.notice = "HOST LEFT THE GAME".into();
        }
    }

    pub fn finish_name(&mut self) {
        if self.name.trim().is_empty() { self.name = random_name(); }
        let _ = std::fs::write(name_file(), &self.name);
        self.editing = false;
        self.selected = 0;
        keyboard(false);
    }

    /// Rate finished ties against humans once, and move from the match to the bracket.
    fn settle(&mut self) {
        let Some(board) = self.board.clone() else { return };
        let me = self.me();
        let Some(seat) = board.seats.iter().position(|s| s.id == me) else { return };
        for (n, tie) in board.ties.iter().enumerate() {
            let Some(winner) = tie.winner else { continue };
            if (tie.a != seat && tie.b != seat) || !self.rated.insert((board.serial, n)) { continue; }
            let other = &board.seats[if tie.a == seat { tie.b } else { tie.a }];
            if other.id != 0 {
                let change = elo_change(self.elo, other.elo, winner == seat);
                self.elo += change;
                self.notice = format!("ELO {}{}", if change < 0 { "-" } else { "+" }, change.abs());
                let _ = std::fs::write(name_file().with_file_name("elo.txt"), self.elo.to_string());
            }
            self.remote = None;
            self.go(Screen::Bracket);
        }
    }

    fn start_host(&mut self) {
        let Some(n) = &self.net else { return };
        let mut seats = vec![Seat { id: n.id, name: self.name.clone(), elo: self.elo }];
        for (id, _) in self.invited.iter().filter(|(_, &a)| a) {
            if let Some(p) = n.peers.get(id) { seats.push(Seat { id: *id, name: p.name.clone(), elo: p.elo }); }
        }
        seats.truncate(8);
        self.notice.clear();
        self.host = Some(Host::new(seats, self.tournament));
        self.invited.clear();
        if self.tournament { self.go(Screen::Bracket); }
    }

    /// Boxes for the current screen. Boxes with an id can be chosen.
    pub fn widgets(&self) -> Vec<Widget> {
        let mut v = Vec::new();
        let slide = |i: usize| (1.0 - (self.since * 4.0 - i as f32 * 0.25).clamp(0.0, 1.0)).powi(3);
        let button = |v: &mut Vec<Widget>, id: usize, mut b: Widget| {
            if self.selected == v.iter().filter(|w| w.id.is_some()).count() {
                b.color = GOLD;
                b.w *= 1.05 + (self.clock * 5.0).sin() * 0.01;
            }
            b.id = Some(id);
            v.push(b);
        };
        let title = |v: &mut Vec<Widget>, text: &str| v.push(boxed(0.0, 0.85 + slide(0) * 0.3, 2.0, 0.18, DARK, text, 0.018));
        if self.editing {
            // Kept in the top half so the phone keyboard does not cover it.
            title(&mut v, "YOUR NAME");
            v.push(boxed(0.0, 0.55, 0.9, 0.18, BLUE, format!("{}-", self.name), 0.02));
            button(&mut v, 20, boxed(-0.25, 0.28, 0.4, 0.15, GREEN, "DONE", 0.014));
            button(&mut v, 21, boxed(0.25, 0.28, 0.4, 0.15, DARK, "RANDOM", 0.014));
            return v;
        }
        match self.screen {
            Screen::Menu => {
                if !self.notice.is_empty() { v.push(boxed(-0.5, -0.27, 0.7, 0.09, DARK, self.notice.clone(), 0.009)); }
                v.push(boxed(-0.5 - slide(0), 0.55, 0.85, 0.28, DARK, "POCKET SOCCER", 0.022));
                v.push(boxed(-0.5 - slide(1), 0.1, 0.7, 0.14, BLUE, self.name.clone(), 0.018));
                v.push(boxed(-0.5 - slide(2), -0.07, 0.7, 0.12, DARK, format!("ELO {}", self.elo), 0.014));
                let level = ["EASY", "NORMAL", "HARD"][self.difficulty];
                let items = ["SINGLE PLAYER".into(), "QUICK MATCH - SOON".into(), "MULTIPLAYER - LAN".into(), "TOURNAMENT - LAN".into(), format!("LEVEL: {level}"), "CHANGE NAME".into(), "EXIT".into()];
                for (i, text) in items.into_iter().enumerate() {
                    button(&mut v, i, boxed(0.5 + slide(i) * 1.2, 0.62 - i as f32 * 0.2, 0.8, 0.17, if i < 4 { BLUE } else { DARK }, text, 0.014));
                }
            }
            Screen::Quick => {
                title(&mut v, "QUICK MATCH");
                v.push(boxed(0.0, 0.1, 1.2, 0.2, BLUE, "ONLINE PLAY IS COMING SOON", 0.014));
                button(&mut v, 9, boxed(0.0, -0.5, 0.5, 0.15, DARK, "BACK", 0.014));
            }
            Screen::Lobby => {
                title(&mut v, if self.tournament { "TOURNAMENT LOBBY" } else { "LAN MULTIPLAYER" });
                let dots = (self.clock * 3.0) as usize % 4;
                let status = if self.net.is_none() { "NETWORK UNAVAILABLE".into() } else { format!("SEARCHING YOUR NETWORK {}", &"---"[..dots]) };
                v.push(boxed(0.0, 0.65, 1.4, 0.1, DARK, status, 0.01));
                if let Some(n) = &self.net {
                    let mut ids: Vec<_> = n.peers.keys().copied().collect();
                    ids.sort();
                    for (i, id) in ids.into_iter().take(7).enumerate() {
                        let p = &n.peers[&id];
                        let state = match self.invited.get(&id) { Some(true) => "JOINED", Some(false) => "INVITED", None => "INVITE" };
                        let color = if self.invited.get(&id) == Some(&true) { GREEN } else { BLUE };
                        button(&mut v, 100 + i, boxed(slide(i), 0.48 - i as f32 * 0.15, 1.4, 0.13, color, format!("{}  ELO {}  {}", p.name, p.elo, state), 0.012));
                    }
                }
                if self.tournament {
                    let joined = 1 + self.invited.values().filter(|&&a| a).count();
                    button(&mut v, 8, boxed(-0.35, -0.68, 0.65, 0.15, GREEN, format!("START {joined}-8"), 0.014));
                    v.push(boxed(0.0, -0.87, 1.4, 0.09, DARK, "EMPTY SLOTS ARE FILLED BY CPU", 0.009));
                }
                button(&mut v, 9, boxed(0.45, -0.68, 0.5, 0.15, DARK, "BACK", 0.014));
                if !self.notice.is_empty() { v.push(boxed(0.0, -0.53, 1.0, 0.08, DARK, self.notice.clone(), 0.009)); }
            }
            Screen::Bracket => {
                if let Some(b) = &self.board {
                    let champ = b.champion();
                    title(&mut v, match b.ties.len() { 1 if b.seats.len() == 2 => "MATCH RESULT", 1..=4 => "QUARTER FINALS", 5 | 6 => "SEMI FINALS", _ => "FINAL" });
                    for n in 0..if b.seats.len() == 2 { 1 } else { 7 } {
                        let (col, row, rows) = if b.seats.len() == 2 { (1, 0, 1) } else if n < 4 { (0, n, 4) } else if n < 6 { (1, n - 4, 2) } else { (2, 0, 1) };
                        let x = -0.66 + col as f32 * 0.66;
                        let y = 0.6 - (row as f32 + 0.5) * 1.3 / rows as f32 - slide(n);
                        let tie = b.ties.get(n);
                        for side in 0..2 {
                            let (mut text, mut color) = ("TBD".to_string(), DARK);
                            if let Some(t) = tie {
                                let seat = if side == 0 { t.a } else { t.b };
                                text = format!("{} {}", b.seats[seat].name, t.score[side]);
                                color = match t.winner { Some(w) if w == seat => GREEN, Some(_) => RED, None => BLUE };
                            }
                            v.push(boxed(x, y + 0.055 - side as f32 * 0.11, 0.56, 0.1, color, text, 0.008));
                        }
                        if let Some(t) = tie.filter(|t| t.winner.is_none()) { v.push(boxed(x, y - 0.14, 0.3, 0.06, DARK, format!("LIVE {}", t.minute), 0.007)); }
                    }
                    if let Some(c) = champ {
                        let pop = (self.clock * 4.0).sin() * 0.02;
                        v.push(boxed(0.45, -0.62, 1.0 + pop, 0.2 + pop, GOLD, format!("WINNER {}", b.seats[c].name), 0.014));
                        for i in 0..40 {
                            let t = self.clock * 0.3 + i as f32 * 0.137;
                            v.push(boxed((i as f32 * 0.618).fract() * 2.0 - 1.0, 1.0 - t.fract() * 2.0, 0.015, 0.035, [GOLD, BLUE, RED, GREEN][i % 4], "", 0.001));
                        }
                    }
                }
                if !self.notice.is_empty() { v.push(boxed(-0.55, -0.66, 0.6, 0.08, DARK, self.notice.clone(), 0.01)); }
                button(&mut v, 9, boxed(0.0, -0.87, 0.5, 0.13, DARK, "LEAVE", 0.012));
            }
            Screen::Paused => {
                title(&mut v, "PAUSED");
                button(&mut v, 12, boxed(0.0, 0.15, 0.7, 0.18, GREEN, "RESUME", 0.016));
                button(&mut v, 9, boxed(0.0, -0.1, 0.7, 0.18, RED, "LEAVE MATCH", 0.016));
            }
            Screen::Playing => {
                if self.world.as_ref().is_some_and(|w| w.over) && self.host.is_none() && self.host_id == 0 {
                    v.push(boxed(0.0, 0.25, 1.0, 0.2, DARK, "FULL TIME", 0.018));
                    button(&mut v, 9, boxed(0.0, 0.0, 0.6, 0.16, BLUE, "MAIN MENU", 0.014));
                }
            }
        }
        if let (Some((id, tournament)), Some(n)) = (self.invite, &self.net) {
            let name = n.peers.get(&id).map_or("PLAYER".into(), |p| p.name.clone());
            v.retain(|w| w.id.is_none());
            v.push(boxed(0.0, 0.05, 1.3, 0.55, DARK, "", 0.001));
            v.push(boxed(0.0, 0.2, 1.2, 0.15, BLUE, format!("{} INVITES YOU", name), 0.013));
            v.push(boxed(0.0, 0.05, 1.2, 0.1, DARK, if tournament { "TOURNAMENT" } else { "FRIENDLY DUEL" }, 0.01));
            button(&mut v, 10, boxed(-0.3, -0.12, 0.5, 0.15, GREEN, "ACCEPT", 0.014));
            button(&mut v, 11, boxed(0.3, -0.12, 0.5, 0.15, RED, "DECLINE", 0.014));
        }
        v
    }

    pub fn hovered(&self) -> Option<usize> {
        let (x, y) = self.cursor;
        self.widgets().iter().rev().find(|w| (x - w.x).abs() < w.w / 2.0 && (y - w.y).abs() < w.h / 2.0).and_then(|w| w.id)
    }

    pub fn menu_key(&mut self, code: KeyCode, el: &ActiveEventLoop) {
        let ids: Vec<usize> = self.widgets().iter().filter_map(|w| w.id).collect();
        let n = ids.len().max(1);
        match code {
            KeyCode::ArrowUp | KeyCode::ArrowLeft => self.selected = (self.selected + n - 1) % n,
            KeyCode::ArrowDown | KeyCode::ArrowRight => self.selected = (self.selected + 1) % n,
            KeyCode::Enter | KeyCode::Space | KeyCode::KeyS => if let Some(&id) = ids.get(self.selected.min(n - 1)) { self.activate(id, el); },
            KeyCode::Escape => if self.screen == Screen::Menu { el.exit() } else { self.leave() },
            _ => {}
        }
    }

    pub fn activate(&mut self, id: usize, el: &ActiveEventLoop) {
        match (&self.screen, id) {
            (_, 10) => if let Some((from, _)) = self.invite.take() {
                self.leave();
                self.host_id = from;
                if let Some(n) = &self.net { n.send(from, &Msg::Accept); }
                self.notice = "WAITING FOR HOST".into();
                self.go(Screen::Bracket);
            },
            (_, 11) => if let Some((from, _)) = self.invite.take() { if let Some(n) = &self.net { n.send(from, &Msg::Decline); } },
            (_, 9) => self.leave(),
            (Screen::Menu, 0) => {
                self.world = Some(World::new(self.difficulty));
                self.night = SystemTime::now().duration_since(UNIX_EPOCH).map_or(false, |d| d.as_micros() % 2 == 1);
                self.go(Screen::Playing);
            }
            (Screen::Menu, 1) => self.go(Screen::Quick),
            (Screen::Menu, 2 | 3) => { self.tournament = id == 3; self.notice.clear(); self.invited.clear(); self.go(Screen::Lobby); }
            (Screen::Menu, 4) => self.difficulty = (self.difficulty + 1) % 3,
            (Screen::Menu, 5) => { self.editing = true; keyboard(true); }
            (_, 20) => self.finish_name(),
            (_, 21) => self.name = random_name(),
            (Screen::Paused, 12) => self.screen = Screen::Playing,
            (Screen::Menu, 6) => el.exit(),
            (Screen::Lobby, 8) => self.start_host(),
            (Screen::Lobby, 100..) => {
                let Some(n) = &self.net else { return };
                let mut ids: Vec<_> = n.peers.keys().copied().collect();
                ids.sort();
                if let Some(&peer) = ids.get(id - 100) {
                    if !self.tournament { self.invited.clear(); }
                    self.invited.entry(peer).or_insert(false);
                    n.send(peer, &Msg::Invite { tournament: self.tournament });
                }
            }
            _ => {}
        }
    }
}
