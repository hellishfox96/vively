use super::*;

pub(super) fn run() -> Result<(), String> {
    let dir = model::directory();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let instance = std::fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join("instance.lock"))
        .map_err(|e| e.to_string())?;
    instance
        .try_lock()
        .map_err(|e| format!("Профиль Vively занят: {e}"))?;
    std::env::set_var("SLINT_BACKEND", "winit-software");
    let ui = App::new().map_err(|e| e.to_string())?;
    let bar = Placement::new().map_err(|e| e.to_string())?;
    let mut state = State::new()?;
    ui.set_native_frame(true);
    bar.set_native_frame(true);
    state.studio.set_native_frame(true);
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    let icon = image::load_from_memory(include_bytes!(concat!(env!("OUT_DIR"), "/vively.png")))
        .map_err(|e| e.to_string())?
        .into_rgba8();
    ui.set_logo(model::ui_image(&icon));
    bar.set_logo(ui.get_logo());
    ui.set_settings_logo(model::ui_image(&model::preview_pixels(
        &icon, 56, 56, false,
    )));
    if let Some((_, a)) = state.screens.first() {
        ui.set_panel_height((a.h - 100).clamp(440, 760));
    }
    state.library_list(&ui);
    state.images(&ui);
    let (_sender, receiver) = bind(&state, &ui, &bar);
    state.show(&ui);
    let timer = Timer::default();
    let mut refresh = Instant::now();
    timer.start(TimerMode::Repeated, Duration::from_millis(30), move || {
        while let Ok((key, value)) = receiver.try_recv() {
            let key = if key == "hide" && state.s.close_action == 2 {
                "exit"
            } else {
                key.as_str()
            };
            if let Err(e) = state.command(&ui, &bar, key, value) {
                desktop::alert(&e);
            }
            if key == "exit" {
                return;
            }
        }
        if refresh.elapsed() >= Duration::from_secs(2) {
            if desktop::monitors() != state.screens {
                state.reload_lists(&ui);
            }
            refresh = Instant::now();
        }
        state.tick(&ui, &bar);
    });
    slint::run_event_loop_until_quit().map_err(|e| e.to_string())
}
