use glam::{vec3, Mat4, Vec3};
use simulation::{World, GOAL_HALF, HALF_L, HALF_W};
use std::sync::Arc;
use wgpu::util::DeviceExt;
use winit::window::Window;

include!("art.rs");

const SHADER: &str = "
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
struct V { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) c: vec4<f32> }
@vertex fn vs(@location(0) p: vec4<f32>, @location(1) uv: vec2<f32>, @location(2) c: vec4<f32>) -> V { return V(p, uv, c); }
@fragment fn fs(v: V) -> @location(0) vec4<f32> {
    let t = textureSample(tex, smp, v.uv);
    if (v.uv.x < 0.0) { return v.c; }
    if (t.a < 0.5) { discard; }
    return t * v.c;
}";
type Vertex = [f32; 10];
type C = [f32; 4];

fn rgb(r: u8, g: u8, b: u8) -> C {
    let f = |v: u8| (v as f32 / 255.0).powf(2.2);
    [f(r), f(g), f(b), 1.0]
}
fn alpha(c: C, a: f32) -> C { [c[0], c[1], c[2], a] }
const WHITE: C = [1.0; 4];

/// A menu box in screen space; (x, y) is its centre.
pub struct Widget { pub x: f32, pub y: f32, pub w: f32, pub h: f32, pub color: [u8; 3], pub a: f32, pub text: String, pub size: f32, pub id: Option<usize> }

struct Draw { o: Vec<Vertex>, m: Mat4, aspect: f32 }

impl Draw {
    fn push(&mut self, p: [f32; 4], uv: [f32; 2], c: C) {
        self.o.push([p[0], p[1], p[2], p[3], uv[0], uv[1], c[0], c[1], c[2], c[3]]);
    }
    /// Solid quad in world space.
    fn world(&mut self, p: [Vec3; 4], c: C) {
        for i in [0, 1, 2, 0, 2, 3] { let v = self.m * p[i].extend(1.0); self.push(v.to_array(), [-1.0; 2], c); }
    }
    fn flat(&mut self, x0: f32, z0: f32, x1: f32, z1: f32, y: f32, c: C) {
        self.world([vec3(x0, y, z0), vec3(x1, y, z0), vec3(x1, y, z1), vec3(x0, y, z1)], c);
    }
    /// Solid polygon (4 corners) in screen space.
    fn poly(&mut self, p: [[f32; 2]; 4], c: C) {
        for i in [0, 1, 2, 0, 2, 3] { self.push([p[i][0], p[i][1], 0.0, 1.0], [-1.0; 2], c); }
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: C) {
        self.poly([[x, y], [x + w, y], [x + w, y - h], [x, y - h]], c);
    }
    fn panel(&mut self, x: f32, y: f32, w: f32, h: f32, fill: C) {
        self.rect(x - 0.004, y + 0.007, w + 0.008, h + 0.014, rgb(215, 215, 220));
        self.rect(x, y, w, h, fill);
    }
    /// Textured rectangle from the atlas; (x, y) is the top left in screen space.
    fn image(&mut self, id: usize, x: f32, y: f32, w: f32, h: f32, z: f32, flip: bool) {
        let [ax, ay, aw, ah] = ART[id];
        let (mut u0, mut u1) = (ax / ATLAS_W as f32, (ax + aw) / ATLAS_W as f32);
        if flip { std::mem::swap(&mut u0, &mut u1); }
        let (v0, v1) = (ay / ATLAS_H as f32, (ay + ah) / ATLAS_H as f32);
        let p = [(x, y, u0, v0), (x + w, y, u1, v0), (x + w, y - h, u1, v1), (x, y - h, u0, v1)];
        for i in [0, 1, 2, 0, 2, 3] { self.push([p[i].0, p[i].1, z, 1.0], [p[i].2, p[i].3], WHITE); }
    }
    /// Art standing on a world point; nearer art is drawn larger for depth.
    fn sprite(&mut self, id: usize, at: Vec3, flip: bool) {
        let c = self.m * at.extend(1.0);
        if c.w <= 0.0 { return; }
        let k = (77.0 / c.w).powf(0.8) / 470.5;
        let (w, h) = (ART[id][2] * k / self.aspect, ART[id][3] * k);
        self.image(id, c.x / c.w - w / 2.0, c.y / c.w + h, w, h, c.z / c.w - 0.001, flip);
    }
    /// Soft oval on the ground.
    fn oval(&mut self, at: Vec3, rx: f32, rz: f32, c: C) {
        for n in 0..16 {
            let p = |i: i32| { let a = i as f32 * 0.3927; at + vec3(a.cos() * rx, 0.0, a.sin() * rz) };
            self.world([at, p(n), p(n + 1), at], c);
        }
    }
    fn disc(&mut self, x: f32, y: f32, r0: f32, r1: f32, c: C) {
        let k = self.aspect;
        for n in 0..32 {
            let p = |i: i32, r: f32| { let a = i as f32 * 0.19635; [x + a.cos() * r / k, y + a.sin() * r] };
            self.poly([p(n, r0), p(n, r1), p(n + 1, r1), p(n + 1, r0)], c);
        }
    }
    fn text(&mut self, s: &str, cx: f32, top: f32, py: f32) {
        const L: [u16; 26] = [0o25755, 0o65656, 0o34443, 0o65556, 0o74647, 0o74644, 0o34553, 0o55755, 0o72227, 0o11152, 0o55655, 0o44447, 0o57755,
            0o65555, 0o25552, 0o65644, 0o25563, 0o65655, 0o34216, 0o72222, 0o55557, 0o55552, 0o55775, 0o55255, 0o55222, 0o71247];
        const D: [u16; 10] = [0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71111, 0o75757, 0o75717];
        let px = py / self.aspect;
        let left = cx - (s.len() as f32 * 4.0 - 1.0) * px / 2.0;
        for (n, ch) in s.chars().enumerate() {
            let g = match ch { 'A'..='Z' => L[ch as usize - 65], '0'..='9' => D[ch as usize - 48], ':' => 0o02020, '+' => 0o02720, '-' => 0o00700, _ => 0 };
            for bit in 0..15 {
                if g >> (14 - bit) & 1 == 1 {
                    self.rect(left + (n * 4 + bit % 3) as f32 * px, top - (bit / 3) as f32 * py, px * 1.1, py * 1.05, WHITE);
                }
            }
        }
    }
}

/// Screen positions (clip space) and radius as a share of height: stick, pass, shoot, sprint, pause.
pub const BUTTONS: [(f32, f32, f32); 5] = [(-0.83, -0.69, 0.2), (0.66, -0.72, 0.14), (0.88, -0.45, 0.14), (0.88, -0.8, 0.13), (0.92, 0.87, 0.07)];

fn pitch(d: &mut Draw) {
    d.flat(-HALF_L - 30.0, -HALF_W - 30.0, HALF_L + 30.0, HALF_W + 30.0, -0.02, rgb(62, 132, 38));
    for i in 0..18 {
        for j in 0..10 {
            let (x, z) = (-HALF_L + i as f32 * 5.833, -HALF_W + j as f32 * 6.8);
            let c = match (i % 2, j % 2) { (0, 0) => rgb(103, 184, 45), (0, _) => rgb(95, 175, 42), (_, 0) => rgb(80, 160, 38), _ => rgb(73, 152, 36) };
            d.flat(x, z, x + 5.833, z + 6.8, 0.0, c);
        }
    }
    for k in 0..10 {
        let t = (10 - k) as f32 * 2.2;
        d.flat(-HALF_L - 30.0, -HALF_W, HALF_L + 30.0, -HALF_W + t, 0.008, alpha(rgb(0, 30, 10), 0.045));
        d.flat(-HALF_L - 30.0, HALF_W - t * 0.6, HALF_L + 30.0, HALF_W, 0.009, alpha(rgb(0, 30, 10), 0.03));
    }
    let white = rgb(222, 240, 205);
    let mut line = |x0: f32, z0: f32, x1: f32, z1: f32| d.flat(x0 - 0.12, z0 - 0.12, x1 + 0.12, z1 + 0.12, 0.02, white);
    for z in [-HALF_W, HALF_W] { line(-HALF_L, z, HALF_L, z); }
    for x in [-HALF_L, 0.0, HALF_L] { line(x, -HALF_W, x, HALF_W); }
    for s in [-1.0f32, 1.0] {
        for (depth, half) in [(16.5, 20.16), (5.5, 9.16)] {
            let e = s * (HALF_L - depth);
            line(e, -half, e, half);
            for z in [-half, half] { line(e.min(s * HALF_L), z, e.max(s * HALF_L), z); }
        }
    }
    let half = (5.5f32 / 9.15).acos();
    for (cx, mid, span) in [(0.0, 0.0, std::f32::consts::PI), (-HALF_L + 11.0, 0.0, half), (HALF_L - 11.0, std::f32::consts::PI, half)] {
        for i in 0..48 {
            let a = mid - span + span * i as f32 / 24.0;
            let b = a + span / 24.0;
            let p = |a: f32, r: f32| vec3(cx + a.cos() * r, 0.02, a.sin() * r);
            d.world([p(a, 9.03), p(b, 9.03), p(b, 9.27), p(a, 9.27)], white);
        }
    }
    for s in [-1.0f32, 1.0] {
        let (x, back) = (s * HALF_L, s * (HALF_L + 2.2));
        let mut bar = |a: Vec3, b: Vec3, t: f32| d.world([a, b, b + vec3(t, t, 0.0), a + vec3(t, t, 0.0)], WHITE);
        for z in [-GOAL_HALF, GOAL_HALF] {
            bar(vec3(x, 0.0, z), vec3(x, 2.44, z), 0.2);
            bar(vec3(x, 2.44, z), vec3(back, 1.8, z), 0.08);
        }
        bar(vec3(x, 2.44, -GOAL_HALF), vec3(x, 2.44, GOAL_HALF), 0.2);
        for i in 0..=12 {
            let z = -GOAL_HALF + i as f32 * GOAL_HALF / 6.0;
            bar(vec3(back, 0.0, z), vec3(back, 1.8, z), 0.04);
            bar(vec3(back, 1.8, z), vec3(x, 2.44, z), 0.04);
        }
    }
}

fn hud(d: &mut Draw, w: &World, scroll: f32, power: f32, tags: &[String; 2]) {
    if power > 0.0 {
        d.rect(-0.2, -0.5, 0.4, 0.04, rgb(20, 20, 30));
        d.rect(-0.195, -0.508, 0.39 * power, 0.024, rgb(255, 190, 0));
    }
    let navy = rgb(30, 34, 46);
    // Crowd strip from the mockup, then placeholder sponsor boards.
    let cw = ART[10][2] / 836.0;
    for i in -2..4 { d.image(10, -1.0 + i as f32 * cw - scroll.rem_euclid(cw), 1.0, cw, 0.215, 0.0, false); }
    let boards = [("YOUR AD", rgb(18, 34, 70)), ("SPONSOR", rgb(20, 70, 130)), ("YOUR BRAND", rgb(22, 22, 26)), ("AD SPACE", rgb(195, 30, 40))];
    for i in 0..12usize {
        let x = -1.0 + i as f32 * 0.36 - scroll.rem_euclid(1.44);
        let (name, c) = boards[i % 4];
        d.rect(x, 0.785, 0.355, 0.09, c);
        d.text(name, x + 0.178, 0.765, 0.01);
    }
    // Score bug, clock and pause.
    d.panel(-0.94, 0.935, 0.5, 0.115, navy);
    d.rect(-0.93, 0.92, 0.04, 0.085, WHITE);
    d.poly([[-0.922, 0.905], [-0.897, 0.877], [-0.897, 0.877], [-0.922, 0.85]], rgb(215, 30, 35));
    d.rect(-0.49, 0.92, 0.04, 0.085, rgb(110, 195, 245));
    d.poly([[-0.458, 0.905], [-0.483, 0.877], [-0.483, 0.877], [-0.458, 0.85]], rgb(25, 70, 150));
    d.text(&tags[0], -0.823, 0.91, 0.013);
    d.text(&format!("{} - {}", w.score[0], w.score[1]), -0.69, 0.91, 0.013);
    d.text(&tags[1], -0.556, 0.91, 0.013);
    let t = w.clock();
    d.panel(-0.405, 0.935, 0.195, 0.115, navy);
    d.text(&format!("{:02}:{:02}", t / 60, t % 60), -0.308, 0.912, 0.014);
    let (px, py, _) = BUTTONS[4];
    d.panel(px - 0.038, py + 0.065, 0.076, 0.13, navy);
    for dx in [-0.018, 0.006] { d.rect(px + dx, py + 0.035, 0.012, 0.07, WHITE); }
    if !w.message.is_empty() { d.rect(-0.25, 0.62, 0.5, 0.1, alpha(navy, 0.8)); d.text(&w.message, 0.0, 0.595, 0.011); }
    // Translucent touch controls.
    let defending = w.owner.is_some_and(|o| w.players[o].team != w.view);
    for (i, (x, y, r)) in BUTTONS.iter().take(4).enumerate() {
        d.disc(*x, *y, 0.0, *r, alpha(rgb(40, 60, 40), 0.45));
        d.disc(*x, *y, r * 0.92, *r, alpha(WHITE, 0.45));
        if i == 0 { d.disc(*x, *y, 0.0, r * 0.44, alpha(WHITE, 0.6)); }
        d.text(if defending { ["", "PRESS", "TACKLE", "SPRINT"] } else { ["", "PASS", "SHOOT", "SPRINT"] }[i], *x, y + 0.025, 0.011);
    }
    // Radar.
    let line = alpha(WHITE, 0.7);
    d.rect(-0.165, -0.585, 0.33, 0.335, alpha(rgb(30, 55, 30), 0.35));
    for (x, y, wd, ht) in [(-0.165, -0.585, 0.33, 0.006), (-0.165, -0.914, 0.33, 0.006), (-0.165, -0.585, 0.004, 0.335), (0.161, -0.585, 0.004, 0.335),
        (-0.002, -0.585, 0.004, 0.335), (-0.165, -0.66, 0.052, 0.006), (-0.165, -0.84, 0.052, 0.006), (-0.116, -0.66, 0.003, 0.186),
        (0.113, -0.66, 0.052, 0.006), (0.113, -0.84, 0.052, 0.006), (0.113, -0.66, 0.003, 0.186)] {
        d.rect(x, y, wd, ht, line);
    }
    d.disc(0.0, -0.752, 0.043, 0.049, line);
    let at = |x: f32, z: f32| (x / HALF_L * 0.155, -0.752 - z / HALF_W * 0.155);
    for p in w.players.iter().filter(|p| !p.off) {
        let (x, y) = at(p.pos.x, p.pos.y);
        d.disc(x, y, 0.0, 0.012, if p.team == 0 { rgb(230, 50, 50) } else { rgb(90, 180, 245) });
    }
    let (x, y) = at(w.ball.x, w.ball.z);
    d.disc(x, y, 0.0, 0.009, WHITE);
}

fn scene(w: &World, aspect: f32, ui: &[Widget], in_match: bool, night: bool, power: f32, tags: &[String; 2]) -> Vec<Vertex> {
    let focus = vec3(w.ball.x.clamp(-32.0, 32.0), 0.0, w.ball.z.clamp(-15.5, 10.0));
    let m = Mat4::perspective_rh(24f32.to_radians(), aspect, 1.0, 400.0) * Mat4::look_at_rh(focus + vec3(0.0, 37.0, 64.0), focus, Vec3::Y);
    let mut d = Draw { o: Vec::new(), m, aspect };
    pitch(&mut d);
    let shadow = alpha(rgb(10, 45, 10), 0.45);
    let mut order: Vec<usize> = (0..22).filter(|&i| !w.players[i].off).collect();
    order.sort_by(|&a, &b| w.players[a].pos.y.total_cmp(&w.players[b].pos.y));
    for i in order {
        let p = &w.players[i];
        let at = vec3(p.pos.x, 0.0, p.pos.y);
        d.oval(at + vec3(0.35, 0.03, 0.0), 1.1, 0.5, shadow);
        d.oval(at + vec3(0.0, 0.035, 0.0), 0.6, 0.35, shadow);
        // Every frame comes from the original art. (id, drawing faces left)
        let n = (p.anim * 1.6) as usize % 3;
        let (id, left) = if i % 11 == 0 { (if p.slide_t > 0.0 { 14 } else { 8 }, true) }
            else if p.slide_t > 0.0 { (if p.team == 0 { 13 } else { 12 }, false) }
            else if p.kick_t > 0.0 { (if p.team == 0 { 0 } else { 5 }, false) }
            else if p.moving { ([[1, 2, 3], [4, 5, 6]][p.team][n], false) }
            else { ([11, 7][p.team], true) };
        let bob = if p.moving { (p.anim * 5.0).sin().abs() * 0.12 } else { 0.0 };
        d.sprite(id, at + vec3(0.0, bob, 0.0), (p.face.x < -0.05) != left);
        if i == w.active[w.view] {
            let c = d.m * at.extend(1.0);
            let (x, y) = (c.x / c.w, c.y / c.w + 0.29);
            d.poly([[x - 0.024, y + 0.072], [x + 0.024, y + 0.072], [x, y], [x, y]], WHITE);
            d.poly([[x - 0.017, y + 0.062], [x + 0.017, y + 0.062], [x, y + 0.013], [x, y + 0.013]], rgb(255, 205, 0));
        }
    }
    d.oval(vec3(w.ball.x + 0.2, 0.03, w.ball.z), 0.45, 0.25, shadow);
    d.sprite(9, w.ball, false);
    if night {
        for v in &mut d.o { v[6] *= 0.6; v[7] *= 0.7; v[8] *= 0.9; }
    }
    if in_match { hud(&mut d, w, focus.x * 0.045, power, tags); }
    for u in ui {
        d.rect(u.x - u.w / 2.0, u.y + u.h / 2.0, u.w, u.h, alpha(rgb(u.color[0], u.color[1], u.color[2]), u.a));
        d.text(&u.text, u.x, u.y + u.size * 2.5, u.size);
    }
    d.o
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    atlas: wgpu::BindGroup,
    depth: wgpu::TextureView,
}

fn depth_view(device: &wgpu::Device, c: &wgpu::SurfaceConfiguration) -> wgpu::TextureView {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None, size: wgpu::Extent3d { width: c.width, height: c.height, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT, view_formats: &[],
    }).create_view(&Default::default())
}

impl Renderer {
    pub async fn new(window: Arc<Window>) -> Self {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(Default::default());
        let surface = instance.create_surface(window).expect("surface");
        let adapter = instance.request_adapter(&wgpu::RequestAdapterOptions { compatible_surface: Some(&surface), ..Default::default() })
            .await.expect("no compatible GPU");
        let info = adapter.get_info();
        crate::crash::log(&format!("gpu: {} ({:?}) {}", info.name, info.backend, info.driver_info));
        let (device, queue) = adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()), ..Default::default()
        }, None).await.expect("device");
        let config = surface.get_default_config(&adapter, size.width.max(1), size.height.max(1)).expect("surface config");
        surface.configure(&device, &config);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None, layout: None,
            vertex: wgpu::VertexState {
                module: &shader, entry_point: Some("vs"), compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Float32x4],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader, entry_point: Some("fs"), compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: config.format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState { format: wgpu::TextureFormat::Depth32Float, depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual, stencil: Default::default(), bias: Default::default() }),
            multisample: Default::default(), multiview: None, cache: None,
        });
        let texture = device.create_texture_with_data(&queue, &wgpu::TextureDescriptor {
            label: None, size: wgpu::Extent3d { width: ATLAS_W, height: ATLAS_H, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[],
        }, wgpu::util::TextureDataOrder::default(), include_bytes!("atlas.rgba"));
        let atlas = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None, layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&texture.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&device.create_sampler(&Default::default())) },
            ],
        });
        let depth = depth_view(&device, &config);
        Self { surface, device, queue, config, pipeline, atlas, depth }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 { return; }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.depth = depth_view(&self.device, &self.config);
    }

    pub fn draw(&mut self, world: &World, ui: &[Widget], in_match: bool, night: bool, power: f32, tags: &[String; 2]) {
        let Ok(frame) = self.surface.get_current_texture() else {
            self.surface.configure(&self.device, &self.config);
            return;
        };
        let view = frame.texture.create_view(&Default::default());
        let verts = scene(world, self.config.width as f32 / self.config.height as f32, ui, in_match, night, power, tags);
        let buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None, contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::VERTEX,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view, resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.atlas, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..verts.len() as u32, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        frame.present();
    }
}
