fn main() {
    let el = winit::event_loop::EventLoop::new().expect("event loop");
    let data = std::env::current_exe().ok().and_then(|p| p.parent().map(Into::into)).unwrap_or_default();
    pocket_soccer::run(el, data);
}
