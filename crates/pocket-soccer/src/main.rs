mod renderer;

use ads::{AdProvider, AdSlot, NoAds};
use gilrs::{Axis, Button, EventType, Gilrs};
use glam::vec2;
use networking::{Offline, QuickMatch};
use renderer::{Renderer, BUTTONS};
use simulation::{Input, World, DT};
use std::{collections::HashSet, sync::Arc, time::Instant};
use winit::{application::ApplicationHandler, event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop}, keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId}};

#[derive(Default, PartialEq)]
enum Screen { #[default] Menu, Playing, Paused, Online }

struct App {
    screen: Screen,
    online: QuickMatch<Offline>,
    difficulty: usize,
    night: bool,
    cursor: (f32, f32),
    held: Option<usize>,
    ads: NoAds,
    pads: Option<Gilrs>,
    stick: glam::Vec2,
    charge: f32,
    name: String,
    editing: bool,
    swipe_from: ((f32, f32), Instant),
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    world: Option<World>,
    keys: HashSet<KeyCode>,
    queued: Input,
    last: Option<Instant>,
    lag: f32,
}

fn name_file() -> std::path::PathBuf {
    std::env::current_exe().map(|p| p.with_file_name("username.txt")).unwrap_or_else(|_| "username.txt".into())
}

fn random_name() -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().subsec_nanos() as usize / 100;
    let first = ["SWIFT", "IRON", "NOVA", "RAPID", "BOLD", "LUCKY", "TURBO", "ROYAL"];
    let second = ["TIGER", "HAWK", "WOLF", "COMET", "BULL", "LION"];
    format!("{} {}", first[n % 8], second[(n / 8) % 6])
}

/// Team tag: two letters of the first word and one of the second, or the first three letters.
fn team_tag(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    match words[..] {
        [a, b, ..] => a.chars().take(2).chain(b.chars().take(1)).collect(),
        _ => name.chars().filter(|c| *c != ' ').take(3).collect(),
    }
}

impl App {
    fn defending(&self) -> bool {
        self.world.as_ref().is_some_and(|w| w.owner.is_some_and(|o| w.players[o].team != 0))
    }

    fn touch_down(&mut self, el: &ActiveEventLoop) {
        let Some(w) = &self.window else { return };
        let aspect = w.inner_size().width as f32 / w.inner_size().height as f32;
        let (cx, cy) = self.cursor;
        self.held = BUTTONS.iter().position(|&(x, y, r)| ((cx - x) * aspect).hypot(cy - y) < r);
        self.swipe_from = (self.cursor, Instant::now());
        match self.held {
            Some(1) if self.defending() => { self.keys.insert(KeyCode::KeyS); }
            Some(2) if !self.defending() => self.key(KeyCode::KeyA, true, el),
            Some(3) => { self.keys.insert(KeyCode::KeyE); }
            Some(4) => self.key(KeyCode::KeyP, true, el),
            _ => {}
        }
    }

    /// eFootball style: tap or swipe a button for different moves.
    fn touch_up(&mut self, el: &ActiveEventLoop) {
        let ((x, y), since) = self.swipe_from;
        let (dx, dy) = (self.cursor.0 - x, self.cursor.1 - y);
        let swiped = dx.hypot(dy) > 0.08;
        match self.held.take() {
            Some(1) if self.defending() => {
                self.keys.remove(&KeyCode::KeyS);
                if swiped || since.elapsed().as_secs_f32() < 0.25 { self.queued.switch = true; }
            }
            Some(1) => {
                if !swiped { self.queued.pass = true; } else if dy > dx.abs() { self.queued.through = true; } else { self.queued.long = true; }
            }
            Some(2) if self.keys.contains(&KeyCode::KeyA) => {
                if swiped { self.queued.curl = if dy.abs() > 0.03 { dy.signum() } else { dx.signum() }; }
                self.key(KeyCode::KeyA, false, el);
            }
            Some(2) => if swiped { self.queued.long = true } else { self.queued.tackle = true },
            Some(3) => { self.keys.remove(&KeyCode::KeyE); }
            _ => {}
        }
    }

    /// PES-style layout, mirroring the gamepad's four face buttons.
    fn key(&mut self, code: KeyCode, down: bool, el: &ActiveEventLoop) {
        if !down {
            self.keys.remove(&code);
            if code == KeyCode::KeyA && self.screen == Screen::Playing {
                self.queued.shoot = true;
                self.queued.power = self.charge;
                // Keyboard/pad finesse: hold Z (R2) and steer up or down.
                if self.keys.contains(&KeyCode::KeyZ) {
                    self.queued.curl = if self.keys.contains(&KeyCode::ArrowDown) { -1.0 } else { 1.0 };
                }
            }
            if code == KeyCode::KeyA { self.charge = 0.0; }
            return;
        }
        self.keys.insert(code);
        match (&self.screen, code) {
            (Screen::Menu, KeyCode::Digit1 | KeyCode::Enter) => {
                self.world = Some(World::new(self.difficulty));
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                self.night = now.as_micros() % 2 == 1;
                self.queued = Input::default();
                self.screen = Screen::Playing;
            }
            (Screen::Menu, KeyCode::Digit2) => { self.online.start(); self.screen = Screen::Online; }
            (Screen::Menu, KeyCode::Digit3) => self.difficulty = (self.difficulty + 1) % 3,
            (Screen::Menu, KeyCode::Digit4) => self.editing = true,
            (Screen::Menu, KeyCode::Escape) => el.exit(),
            (Screen::Online, KeyCode::Escape) => { self.online.cancel(); self.screen = Screen::Menu; }
            (Screen::Playing, KeyCode::KeyP) => self.screen = Screen::Paused,
            (Screen::Paused, KeyCode::KeyP) => self.screen = Screen::Playing,
            (_, KeyCode::Escape) => self.screen = Screen::Menu,
            (Screen::Playing, KeyCode::KeyS) => self.queued.pass = true,
            (Screen::Playing, KeyCode::KeyW) => self.queued.through = true,
            (Screen::Playing, KeyCode::KeyD) => self.queued.long = true,
            (Screen::Playing, KeyCode::KeyQ) => self.queued.switch = true,
            _ => {}
        }
    }

    fn poll_pad(&mut self, el: &ActiveEventLoop) {
        let map = |b| Some(match b {
            Button::South => KeyCode::KeyS, Button::East => KeyCode::KeyD, Button::North => KeyCode::KeyW, Button::West => KeyCode::KeyA,
            Button::LeftTrigger => KeyCode::KeyQ, Button::RightTrigger => KeyCode::KeyE, Button::Start => KeyCode::KeyP, Button::RightTrigger2 => KeyCode::KeyZ,
            Button::Select => KeyCode::Escape, _ => return None,
        });
        while let Some(event) = self.pads.as_mut().and_then(|g| g.next_event()) {
            match event.event {
                EventType::ButtonPressed(b, _) => {
                    if b == Button::South && self.screen == Screen::Menu { self.key(KeyCode::Enter, true, el); }
                    else if let Some(code) = map(b) { self.key(code, true, el); }
                }
                EventType::ButtonReleased(b, _) => if let Some(code) = map(b) { self.key(code, false, el); },
                _ => {}
            }
        }
        self.stick = self.pads.as_ref().and_then(|g| g.gamepads().next())
            .map_or(glam::Vec2::ZERO, |(_, p)| vec2(p.value(Axis::LeftStickX), -p.value(Axis::LeftStickY)));
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() { return; }
        let window = Arc::new(el.create_window(Window::default_attributes().with_title("Pocket Soccer").with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))).expect("window"));
        self.renderer = Some(pollster::block_on(Renderer::new(window.clone())));
        self.window = Some(window);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => if let Some(r) = &mut self.renderer { r.resize(s.width, s.height) },
            WindowEvent::Focused(false) => { self.keys.clear(); self.charge = 0.0; }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(w) = &self.window {
                    let s = w.inner_size();
                    self.cursor = (position.x as f32 / s.width as f32 * 2.0 - 1.0, 1.0 - position.y as f32 / s.height as f32 * 2.0);
                }
            }
            WindowEvent::MouseInput { state, button: winit::event::MouseButton::Left, .. } => {
                if state == ElementState::Pressed { self.touch_down(el); } else { self.touch_up(el); }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else { return };
                let down = event.state == ElementState::Pressed;
                if self.editing {
                    if !down { return; }
                    match code {
                        KeyCode::Enter | KeyCode::Escape => {
                            if self.name.trim().is_empty() { self.name = random_name(); }
                            let _ = std::fs::write(name_file(), &self.name);
                            self.editing = false;
                        }
                        KeyCode::Backspace => { self.name.pop(); }
                        _ => for c in event.text.iter().flat_map(|t| t.chars()) {
                            if (c.is_ascii_alphanumeric() || c == ' ') && self.name.len() < 12 { self.name.push(c.to_ascii_uppercase()); }
                        },
                    }
                } else if !event.repeat { self.key(code, down, el); }
            }
            WindowEvent::RedrawRequested => {
                self.poll_pad(el);
                let now = Instant::now();
                self.lag += self.last.map_or(0.0, |t| (now - t).as_secs_f32()).min(0.1);
                self.last = Some(now);
                self.online.update();
                while self.lag >= DT {
                    let axis = |neg, pos| (self.keys.contains(&pos) as i8 - self.keys.contains(&neg) as i8) as f32;
                    let mut input = std::mem::take(&mut self.queued);
                    input.dir = vec2(axis(KeyCode::ArrowLeft, KeyCode::ArrowRight), axis(KeyCode::ArrowUp, KeyCode::ArrowDown));
                    if self.stick.length() > 0.3 { input.dir = self.stick; }
                    input.press = self.keys.contains(&KeyCode::KeyS);
                    if self.keys.contains(&KeyCode::KeyA) { self.charge = (self.charge + DT * 1.4).min(1.0); }
                    input.sprint = self.keys.contains(&KeyCode::KeyE);
                    if self.held == Some(0) {
                        let (x, y, _) = BUTTONS[0];
                        input.dir = vec2(self.cursor.0 - x, y - self.cursor.1).normalize_or_zero();
                    }
                    if self.screen == Screen::Playing {
                        if let Some(world) = &mut self.world {
                            let before = (world.second_half, world.over);
                            world.step(input);
                            // Ad break points; NoAds ignores them.
                            if !before.0 && world.second_half { let _ = self.ads.show(AdSlot::HalfTime); }
                            if !before.1 && world.over { let _ = self.ads.show(AdSlot::FullTime); }
                        }
                    }
                    self.lag -= DT;
                }
                let level = ["EASY", "NORMAL", "HARD"][self.difficulty];
                let menu: Vec<String> = match self.screen {
                    Screen::Menu => vec!["POCKET SOCCER".into(), "1 PLAY MATCH".into(), "2 QUICK MATCH".into(), format!("3 LEVEL: {level}"), format!("4 NAME: {}", self.name)],
                    Screen::Online => vec!["QUICK MATCH".into(), self.online.status.into(), "ESC BACK".into()],
                    Screen::Paused => vec!["PAUSED".into(), "P RESUME".into(), "ESC MENU".into()],
                    Screen::Playing => Vec::new(),
                };
                let menu = if self.editing { vec!["YOUR NAME".into(), format!("{}-", self.name), "ENTER SAVE".into()] } else { menu };
                let tag = team_tag(&self.name);
                let idle = World::new(1);
                if let Some(r) = &mut self.renderer {
                    r.draw(self.world.as_ref().unwrap_or(&idle), &menu, self.night, self.charge, &tag);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(w) = &self.window { w.request_redraw(); }
    }
}

fn main() {
    let el = EventLoop::new().expect("event loop");
    el.set_control_flow(ControlFlow::Poll);
    let name = std::fs::read_to_string(name_file()).ok().filter(|n| !n.trim().is_empty()).unwrap_or_else(random_name);
    let _ = std::fs::write(name_file(), &name);
    el.run_app(&mut App { name, pads: Gilrs::new().ok(), swipe_from: ((0.0, 0.0), Instant::now()), screen: Default::default(), online: Default::default(), difficulty: Default::default(), night: Default::default(), cursor: Default::default(), held: Default::default(), ads: Default::default(), stick: Default::default(), charge: Default::default(), editing: Default::default(), window: Default::default(), renderer: Default::default(), world: Default::default(), keys: Default::default(), queued: Default::default(), last: Default::default(), lag: Default::default() }).expect("run");
}
