fn main() {
    let data: std::path::PathBuf = std::env::current_exe().ok().and_then(|p| p.parent().map(Into::into)).unwrap_or_default();
    pocket_soccer::crash::start(&data);
    let el = winit::event_loop::EventLoop::new().expect("event loop");
    pocket_soccer::run(el, data);
}
