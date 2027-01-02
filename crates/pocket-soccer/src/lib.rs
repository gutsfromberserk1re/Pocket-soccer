mod renderer;

use ads::{AdProvider, AdSlot, NoAds};
use gilrs::{Axis, Button, EventType, Gilrs};
use glam::vec2;
mod ui;
pub mod crash;
#[cfg(target_os = "android")]
mod android;
use networking::{elo_change, Host, Msg, Net, Seat, Board};
use std::collections::HashMap;
use renderer::{Renderer, BUTTONS};
use simulation::{Input, World, DT};
use std::{collections::HashSet, sync::Arc, time::{Instant, SystemTime, UNIX_EPOCH}};
use winit::{application::ApplicationHandler, event::{ElementState, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop}, keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
    window::{Window, WindowId}};

#[derive(Default, PartialEq)]
pub enum Screen { #[default] Menu, Playing, Paused, Quick, Lobby, Bracket }

struct App {
    screen: Screen,
    net: Option<Net>,
    host: Option<Host>,
    host_id: u64,
    board: Option<Board>,
    remote: Option<(World, [String; 2])>,
    invite: Option<(u64, bool)>,
    invited: HashMap<u64, bool>,
    tournament: bool,
    rated: HashSet<(u64, usize)>,
    elo: i32,
    selected: usize,
    since: f32,
    clock: f32,
    notice: String,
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
    stick_touch: Option<(u64, (f32, f32))>,
    action_touch: Option<u64>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    world: Option<World>,
    keys: HashSet<KeyCode>,
    queued: Input,
    last: Option<Instant>,
    lag: f32,
}

static DATA: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

fn name_file() -> std::path::PathBuf {
    DATA.get().cloned().unwrap_or_default().join("username.txt")
}

fn keyboard(_show: bool) {
    #[cfg(target_os = "android")]
    android::keyboard(_show);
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
        if self.screen != Screen::Playing {
            if let Some(id) = self.hovered() { self.activate(id, el); }
            return;
        }
        let (cx, cy) = self.cursor;
        if self.world_over() { if self.hovered().is_some() { self.leave(); } return; }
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
        if self.screen != Screen::Playing && self.screen != Screen::Paused {
            self.menu_key(code, el);
            return;
        }
        match (&self.screen, code) {
            (Screen::Playing, KeyCode::KeyP) => self.screen = Screen::Paused,
            (Screen::Paused, KeyCode::KeyP) => self.screen = Screen::Playing,
            (_, KeyCode::Escape) => self.leave(),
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
            Button::Select => KeyCode::Escape, Button::DPadUp => KeyCode::ArrowUp, Button::DPadDown => KeyCode::ArrowDown, _ => return None,
        });
        while let Some(event) = self.pads.as_mut().and_then(|g| g.next_event()) {
            match event.event {
                EventType::ButtonPressed(b, _) => {
                    if b == Button::South && self.screen != Screen::Playing { self.key(KeyCode::Enter, true, el); }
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

impl App {
    /// One finger can steer while another presses the action buttons.
    fn touch(&mut self, t: winit::event::Touch, el: &ActiveEventLoop) {
        let Some(size) = self.window.as_ref().map(|w| w.inner_size()) else { return };
        let pos = ((t.location.x / size.width.max(1) as f64 * 2.0 - 1.0) as f32, (1.0 - t.location.y / size.height.max(1) as f64 * 2.0) as f32);
        let (x, y, r) = BUTTONS[0];
        let on_stick = ((pos.0 - x) * size.width as f32 / size.height.max(1) as f32).hypot(pos.1 - y) < r * 1.3;
        let is_stick = self.stick_touch.is_some_and(|(id, _)| id == t.id);
        match t.phase {
            TouchPhase::Started if self.screen == Screen::Playing && self.world_over() => self.leave(),
            TouchPhase::Started if self.screen == Screen::Playing && on_stick => self.stick_touch = Some((t.id, pos)),
            TouchPhase::Started if self.action_touch.is_none() => {
                self.action_touch = Some(t.id);
                self.cursor = pos;
                self.touch_down(el);
            }
            TouchPhase::Moved if is_stick => self.stick_touch = Some((t.id, pos)),
            TouchPhase::Moved if self.action_touch == Some(t.id) => self.cursor = pos,
            TouchPhase::Ended | TouchPhase::Cancelled if is_stick => self.stick_touch = None,
            TouchPhase::Ended | TouchPhase::Cancelled if self.action_touch == Some(t.id) => {
                self.action_touch = None;
                self.cursor = pos;
                self.touch_up(el);
            }
            _ => {}
        }
    }

    fn world_over(&self) -> bool {
        self.host.is_none() && self.host_id == 0 && self.world.as_ref().is_some_and(|w| w.over)
    }
}

impl ApplicationHandler for App {
    // Android destroys the surface in the background; `resumed` builds it again.
    fn suspended(&mut self, _: &ActiveEventLoop) {
        if cfg!(target_os = "android") {
            self.renderer = None;
            self.window = None;
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() { return; }
        let window = Arc::new(el.create_window(Window::default_attributes().with_title("Pocket Soccer").with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))).expect("window"));
        crash::log("window created, starting graphics");
        self.renderer = Some(pollster::block_on(Renderer::new(window.clone())));
        crash::log("graphics ready");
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
            WindowEvent::CursorEntered { .. } => {}
            WindowEvent::Touch(t) => self.touch(t, el),
            WindowEvent::MouseInput { state, button: winit::event::MouseButton::Left, .. } => {
                if state == ElementState::Pressed { self.touch_down(el); } else { self.touch_up(el); }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let down = event.state == ElementState::Pressed;
                // Android's Back button acts as Esc.
                let back = event.logical_key == Key::Named(NamedKey::BrowserBack);
                let code = match event.physical_key {
                    _ if back => KeyCode::Escape,
                    PhysicalKey::Code(code) => code,
                    _ if self.editing => KeyCode::F35,
                    _ => return,
                };
                if self.editing {
                    if !down { return; }
                    match code {
                        KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Escape => self.finish_name(),
                        KeyCode::Backspace => { self.name.pop(); }
                        _ => {
                            // Some soft keyboards send only key codes, with no text.
                            let typed = event.text.map(|t| t.to_string()).unwrap_or_else(|| {
                                let key = format!("{code:?}");
                                match key.strip_prefix("Key").or_else(|| key.strip_prefix("Digit")) {
                                    Some(c) => c.to_string(),
                                    None if code == KeyCode::Space => " ".to_string(),
                                    None => String::new(),
                                }
                            });
                            for c in typed.chars() {
                                if (c.is_ascii_alphanumeric() || c == ' ') && self.name.len() < 12 { self.name.push(c.to_ascii_uppercase()); }
                            }
                        }
                    }
                } else if !event.repeat { self.key(code, down, el); }
            }
            WindowEvent::RedrawRequested => {
                self.poll_pad(el);
                let now = Instant::now();
                self.lag += self.last.map_or(0.0, |t| (now - t).as_secs_f32()).min(0.1);
                self.last = Some(now);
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
                    if let Some((_, p)) = self.stick_touch {
                        let (x, y, _) = BUTTONS[0];
                        input.dir = vec2(p.0 - x, y - p.1).normalize_or_zero();
                    }
                    self.update(input);
                    self.lag -= DT;
                }
                let widgets = self.widgets();
                let in_match = matches!(self.screen, Screen::Playing | Screen::Paused);
                let (world, tags) = self.view();
                if let Some(r) = &mut self.renderer {
                    r.draw(&world, &widgets, in_match, self.night, self.charge, &tags);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(w) = &self.window { w.request_redraw(); }
    }
}

/// Shared by the desktop and Android entry points. Saves go into `data`.
pub fn run(el: EventLoop<()>, data: std::path::PathBuf) {
    let _ = DATA.set(data);
    crash::log("event loop ready");
    el.set_control_flow(ControlFlow::Poll);
    let name = std::fs::read_to_string(name_file()).ok().filter(|n| !n.trim().is_empty()).unwrap_or_else(random_name);
    let _ = std::fs::write(name_file(), &name);
    let elo = std::fs::read_to_string(name_file().with_file_name("elo.txt")).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(1000);
    el.run_app(&mut App { name, elo, net: Net::open(), pads: Gilrs::new().ok(), swipe_from: ((0.0, 0.0), Instant::now()), stick_touch: None, action_touch: None, screen: Default::default(), host: Default::default(), host_id: Default::default(), board: Default::default(), remote: Default::default(), invite: Default::default(), invited: Default::default(), tournament: Default::default(), rated: Default::default(), selected: Default::default(), since: Default::default(), clock: Default::default(), notice: Default::default(), difficulty: Default::default(), night: Default::default(), cursor: Default::default(), held: Default::default(), ads: Default::default(), stick: Default::default(), charge: Default::default(), editing: Default::default(), window: Default::default(), renderer: Default::default(), world: Default::default(), keys: Default::default(), queued: Default::default(), last: Default::default(), lag: Default::default() }).expect("run");
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let data = app.internal_data_path().unwrap_or_default();
    // External storage can be read over USB; internal storage cannot.
    crash::start(&app.external_data_path().unwrap_or_else(|| data.clone()));
    android::init(app.vm_as_ptr().cast(), app.activity_as_ptr().cast());
    let el = EventLoop::builder().with_android_app(app).build().expect("event loop");
    run(el, data);
}
