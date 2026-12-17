#[test]
fn default_model_frames_and_custom_fallbacks() {
    let mut s = Settings::default();
    let m = Model::load(&s).unwrap();
    assert!(m.blink);
    for i in 0..5 {
        assert_eq!(studio::resolve(&s, i), i);
        assert_eq!(m.frames[i].dimensions(), m.frames[0].dimensions());
        assert!(m.frames[i].pixels().any(|p| p[3] != 0));
        assert!(!m.frames[..i].contains(&m.frames[i]));
    }
    let mut engine = studio::Engine::new(&s);
    assert_eq!(engine.react(&s, 1, 0.7, 1), 3);
    assert_eq!(engine.react(&s, 65000, 0., 0), 4);
    s.idle_png = "rust/Idle.png".into();
    let custom = Model::load(&s).unwrap();
    assert!(!custom.blink);
    assert_eq!(studio::resolve(&s, 3), 1);
    assert_eq!(studio::resolve(&s, 4), 0);
    assert_eq!(engine.react(&s, 66000, 0., 0), 0);
    assert!(custom.frames[3].is_empty() && custom.frames[4].is_empty());
}

#[test]
fn studio_profiles_and_states() {
    let mut s = Settings::default();
    s.set_path(3, "shout.png".into());
    s.set_path(4, "sleep.png".into());
    s.set_path(9, "э.png".into());
    s.studio.sleep = 1;
    s.studio.motion = true;
    s.voice_samples = vec![String::new(), "0.5 0.1".into()];
    let xml = quick_xml::se::to_string(&s).unwrap();
    let t: Settings = quick_xml::de::from_str(&xml).unwrap();
    assert_eq!(s.paths(), t.paths());
    assert_eq!(s.voice_samples, t.voice_samples);
    assert!(s.studio == t.studio);
    let mut e = studio::Engine::new(&s);
    assert_eq!(e.react(&s, 100, 0.07, 1), 1);
    assert_eq!(e.react(&s, 200, 0.5, 1), 3);
    assert_eq!(e.react(&s, 590, 0., 0), 3);
    assert_eq!(e.react(&s, 650, 0., 0), 0);
    assert_eq!(e.react(&s, 1700, 0., 2), 4);
    s.muted = true;
    assert_ne!(e.react(&s, 1900, 1., 0), 3);
    assert_eq!(studio::resolve(&s, 6), 1);
    assert_eq!(studio::resolve(&s, 9), 9);
    assert_eq!(studio::resolve(&s, 11), 0);
    assert_eq!(studio::resolve(&s, 13), 1);
    s.set_path(7, "и.png".into());
    s.set_path(8, "у.png".into());
    assert_eq!(studio::resolve(&s, 12), 7);
    assert_eq!(studio::resolve(&s, 14), 8);
    s.set_path(14, "ш.png".into());
    assert_eq!(studio::resolve(&s, 14), 14);
}
#[test]
#[ignore = "interactive Windows Studio layout"]
fn studio_layout() {
    use slint::Model as _;
    let ui = App::new().unwrap();
    ui.set_logo(model::ui_image(
        &image::load_from_memory(include_bytes!(concat!(env!("OUT_DIR"), "/vively.png")))
            .unwrap()
            .into_rgba8(),
    ));
    let mut state = State::new().unwrap();
    state.s = Settings::default();
    state.library.clear();
    state.model = Model::load(&state.s).unwrap();
    state.images(&ui);
    state.sync(&ui);
    ui.show().unwrap();
    let (send, events) = mpsc::channel();
    state
        .studio
        .on_action(move |key, v| send.send((key.to_string(), v)).unwrap());
    let timer = Timer::default();
    let mut step: i32 = -1;
    let toolbar = Placement::new().unwrap();
    timer.start(TimerMode::Repeated, Duration::from_millis(180), move || {
        let window = state.studio.window();
        let size = window.size().to_logical(window.scale_factor());
        let (w, h) = (size.width, size.height);
        let right = w - (w * 0.28).clamp(282., 340.);
        let select_mode = |state: &mut State, expected: i32| {
            let t = &state.studio;
            t.window().take_snapshot().unwrap();
            click(t, right + 125., 153.);
            assert!(t.get_mode_open());
            let shot = t.window().take_snapshot().unwrap();
            if expected == 0 {
                image::save_buffer(
                    "target/lip-menu.png",
                    shot.as_bytes(),
                    shot.width(),
                    shot.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                click(t, 500., 250.);
                assert!(!t.get_mode_open());
                assert!(events.try_recv().is_err());
                assert_eq!(state.s.studio.lip, 2);
                click(t, right + 125., 153.);
                t.window().take_snapshot().unwrap();
            }
            click(t, right + 105., 198. + expected as f32 * 36.);
            assert!(!t.get_mode_open());
            let (key, v) = events.try_recv().expect("menu must send a selection");
            assert_eq!((key.as_str(), v), ("lip", expected));
            state
                .command(&ui, &toolbar, &format!("st-{key}"), v)
                .unwrap();
            assert_eq!(state.s.studio.lip, expected);
            assert_eq!(state.studio.get_nums().row_data(5), Some(expected));
        };
        if (1..=6).contains(&step) {
            let shot = state.studio.window().take_snapshot().unwrap();
            image::save_buffer(
                format!("target/studio-{}.png", step - 1),
                shot.as_bytes(),
                shot.width(),
                shot.height(),
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        match step {
            -1 => {
                // Open after winit has started, just like the main window button.
                state.open_studio(&ui).unwrap();
                assert!(!ui.window().is_visible());
                assert!(!hwnd(&state.studio).is_null());
            }
            0 => {
                state.studio_command(&ui, "st-pick", 0).unwrap();
                state.studio_tick(1000, 0);
                let window = state.studio.window();
                let dpi = window.scale_factor();
                assert_eq!(
                    state.studio.get_logo().size().width,
                    (32.0 * dpi).round() as u32
                );
                unsafe {
                    let handle = hwnd(&state.studio);
                    for (x, expected) in [(125., HTCLIENT), (340., HTCAPTION)] {
                        let mut p = POINT {
                            x: (x * dpi).round() as i32,
                            y: (26. * dpi).round() as i32,
                        };
                        windows_sys::Win32::Graphics::Gdi::ClientToScreen(handle, &mut p);
                        let pos = ((p.y as u16 as isize) << 16) | p.x as u16 as isize;
                        assert_eq!(
                            SendMessageW(handle, WM_NCHITTEST, 0, pos),
                            expected as isize
                        );
                    }
                }
                click(&state.studio, 125., 26.);
                assert!(state.studio.get_saving());
                let empty = state.studio.window().take_snapshot().unwrap();
                image::save_buffer(
                    "target/save-empty.png",
                    empty.as_bytes(),
                    empty.width(),
                    empty.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                click(&state.studio, 300., 90.);
                assert!(!state.studio.get_saving());
                let shot = state.studio.window().take_snapshot().unwrap();
                image::save_buffer(
                    "target/studio-idle.png",
                    shot.as_bytes(),
                    shot.width(),
                    shot.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                state.studio_command(&ui, "st-pick", 3).unwrap();
            }
            1 => {
                click(&state.studio, right - 60., h - 30.);
                state.studio_command(&ui, "st-pick", 4).unwrap();
            }
            2 => {
                click(&state.studio, right - 60., h - 30.);
                click(&state.studio, 110., h - 78.);
                assert_eq!(events.try_recv().unwrap(), ("new".into(), 0));
                for _ in 0..5 {
                    state.studio_command(&ui, "st-new", 0).unwrap();
                }
                state.studio.set_draft("Ярость".into());
                state.studio_command(&ui, "st-rename", 0).unwrap();
                state.studio_command(&ui, "st-threshold", 55).unwrap();
                state.studio_command(&ui, "st-scale", 110).unwrap();
            }
            3 => {
                state.studio_command(&ui, "st-trigger", 3).unwrap();
                state.studio_command(&ui, "st-pin", 0).unwrap();
                assert_eq!(state.engine.react(&state.s, 200, 0., 0), 19);
                state.studio_command(&ui, "st-auto", 0).unwrap();
                assert_eq!(state.engine.react(&state.s, 201, 0., 0), 0);
                state.studio.set_tab(2);
                state.studio_command(&ui, "st-pick", 5).unwrap();
                select_mode(&mut state, 2);
            }
            4 => {
                for idx in 0..9 {
                    let v = if idx < 5 { 5 + idx } else { 6 + idx };
                    state.engine.begin_training(idx as usize, 2000);
                    state.studio.set_recording(v);
                    state.studio_tick(2200, 1);
                    let pcm: Vec<_> = (0..960)
                        .map(|p| ((p as f32 * 0.1 * (idx + 1) as f32).sin() * 8000.) as i16)
                        .collect();
                    for i in 0..20 {
                        state.engine.sample(&state.s, &pcm, 0.17, 2400 + i * 20);
                    }
                    state.studio_tick(4100, 1);
                    assert_eq!(state.studio.get_recording(), -1);
                    assert!(!state.s.voice_samples[idx as usize].is_empty());
                }
                state.engine.begin_training(0, 5000);
                let old = state.s.voice_samples.clone();
                state.studio_tick(7100, 0);
                assert_eq!(state.s.voice_samples, old);
                assert!(state.studio.get_status().contains("тихо"));
            }
            5 => {
                let w = state.studio.window();
                w.dispatch_event(slint::platform::WindowEvent::PointerMoved {
                    position: slint::LogicalPosition::new(size.width - 25., 120.),
                });
                let shot = w.take_snapshot().unwrap();
                image::save_buffer(
                    "target/studio-tip.png",
                    shot.as_bytes(),
                    shot.width(),
                    shot.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                w.dispatch_event(slint::platform::WindowEvent::PointerMoved {
                    position: slint::LogicalPosition::new(720., 100.),
                });
                assert!(shot.as_bytes() != w.take_snapshot().unwrap().as_bytes());
                select_mode(&mut state, 0);
                assert_eq!(state.studio.get_selected(), 0);
                step = 20;
                state.studio_tick(8000, 1);
                return;
            }
            20 | 21 => {
                let shot = state.studio.window().take_snapshot().unwrap();
                image::save_buffer(
                    format!("target/lip-mode-{}.png", step - 20),
                    shot.as_bytes(),
                    shot.width(),
                    shot.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                if step == 20 {
                    select_mode(&mut state, 1);
                    assert_eq!(state.studio.get_selected(), 8);
                    state.studio_tick(8000, 1);
                    step = 21;
                    return;
                }
                click(&state.studio, 90., 140.);
                assert_eq!(events.try_recv().unwrap(), ("pick".into(), 8));
                select_mode(&mut state, 2);
                step = 5;
                let base = Path::new("target").join(format!(
                    "studio-library-{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos()
                ));
                state.save_model(&ui, "Луна", &base).unwrap();
                state.save_at = None;
                let saved = library::list(&base).unwrap()[0].apply(&Settings::default());
                assert_eq!(saved.studio.lip, 2);
                assert_eq!(saved.studio.reactions[4].name, "Ярость");
                assert_eq!(saved.studio.reactions[4].scale, 110);
                for name in ["Сумерки", "Эфир", "Весна", "Зима", "Лето"] {
                    state.save_model(&ui, name, &base).unwrap();
                }
                let t = &state.studio;
                click(t, 125., 26.);
                t.window().take_snapshot().unwrap();
                click(t, w / 2. - 95., h / 2. + 5.);
                assert_eq!(t.get_draft(), "Зима");
                let shot = t.window().take_snapshot().unwrap();
                image::save_buffer(
                    "target/save-library.png",
                    shot.as_bytes(),
                    shot.width(),
                    shot.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                click(t, w / 2. + 80., h / 2. + 156.);
                let (action, index) = events.try_recv().unwrap();
                assert_eq!((action.as_str(), index), ("overwrite", 1));
                let name = t.get_draft();
                state.s.studio.limit = 63;
                assert!(state.save_model(&ui, &name, &base).is_err());
                let mut invalid = state.s.clone();
                invalid.idle_png = base.join("missing.png").to_string_lossy().into_owned();
                assert!(library::save(&base, &name, &invalid, Some(&state.library[1])).is_err());
                assert_eq!(library::list(&base).unwrap().len(), 6);
                state
                    .save_studio_model(&ui, &name, &base, Some(index as usize))
                    .unwrap();
                state.studio.set_saving(false);
                state.save_at = None;
                let entries = library::list(&base).unwrap();
                assert_eq!(entries.len(), 6);
                assert_eq!(entries[0].name, "Зима");
                assert_eq!(entries[0].apply(&Settings::default()).studio.limit, 63);
                assert_eq!(entries[1].name, "Лето");
                assert_eq!(ui.get_current_model(), 0);
                state.studio.set_tab(0);
                state.studio_command(&ui, "st-pick", 19).unwrap();
                state.studio_command(&ui, "st-delete", 0).unwrap();
                assert_eq!(state.s.studio.reactions.len(), 4);
                assert_eq!(state.studio.get_selected(), 0);
                state.studio_command(&ui, "st-pick", 1).unwrap();
                state.studio_command(&ui, "st-shake", 7).unwrap();
                state.studio_command(&ui, "st-speed", 11).unwrap();
                state.studio_command(&ui, "st-speech-shake", 0).unwrap();
                assert_eq!(model::amplitude(&state.s, 1), 0);
                state.studio_command(&ui, "st-speech-shake", 0).unwrap();
                assert_eq!(model::amplitude(&state.s, 1), 7);
                assert_eq!(state.s.shake_speed, 11);
            }
            6 => {
                state.studio_command(&ui, "st-close", 0).unwrap();
                assert!(!state.studio.window().is_visible());
                assert!(ui.window().is_visible());
                ui.set_version(env!("CARGO_PKG_VERSION").into());
                ui.set_settings_logo(ui.get_logo());
                ui.set_inputs(strings(["По умолчанию".into()]));
                ui.set_mic_status("Уровень · 6.0 % RMS".into());
                ui.set_level(0.06);
                let third = ui.get_frame_width() as f32 / 3.;
                let y = ui.get_panel_height() as f32 - 30.;
                for (boundary, left) in [(third, 0), (2. * third, 1)] {
                    click(&ui, boundary - 1., y);
                    assert_eq!(ui.get_page(), left);
                    click(&ui, boundary + 1., y);
                    assert_eq!(ui.get_page(), left + 1);
                }
                click(&ui, 190., y);
            }
            7..=9 => {
                let i = (step - 7) as usize;
                assert_eq!(ui.get_page(), [1, 2, 0][i]);
                let shot = ui.window().take_snapshot().unwrap();
                image::save_buffer(
                    format!("target/navigation-{i}.png"),
                    shot.as_bytes(),
                    shot.width(),
                    shot.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                if i == 1 {
                    click(&ui, 90., 160.);
                    assert_eq!(ui.get_picker(), 4);
                    ui.set_picker(-1);
                }
                if i < 2 {
                    click(&ui, [316., 63.][i], ui.get_panel_height() as f32 - 30.);
                    step += 1;
                    return;
                }
                ui.set_unsaved(true);
                ui.set_library_open(true);
            }
            10 => {
                click(&ui, 90., 240.);
            }
            11 => {
                let shot = ui.window().take_snapshot().unwrap();
                image::save_buffer(
                    "target/confirm-switch.png",
                    shot.as_bytes(),
                    shot.width(),
                    shot.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                let (tx, rx) = mpsc::channel();
                ui.on_change(move |key, i| tx.send((key.to_string(), i)).unwrap());
                click(&ui, 85., 440.);
                assert!(rx.try_recv().is_err());
                assert!(ui.get_library_open());
                click(&ui, 90., 240.);
                click(&ui, 250., 440.);
                assert_eq!(rx.try_recv().unwrap(), ("select-model".into(), 0));
                slint::quit_event_loop().unwrap();
                return;
            }
            _ => unreachable!(),
        }
        state.studio_tick(8000, 1);
        step += 1;
    });
    slint::run_event_loop().unwrap();
}

use super::*;
#[test]
fn custom_reactions() {
    let mut s = Settings::default();
    s.studio.scales = vec![100, 105, 95, 120, 100];
    for (trigger, threshold) in [(0, 55), (0, 40), (1, 10), (2, 10)] {
        s.studio.reactions.push(model::Reaction {
            enabled: true,
            trigger,
            threshold,
            seconds: 2,
            hold: 100,
            ..Default::default()
        });
    }
    let xml = quick_xml::se::to_string(&s).unwrap();
    let t: Settings = quick_xml::de::from_str(&xml).unwrap();
    assert!(s.studio == t.studio);
    let mut e = studio::Engine::new(&s);
    assert_eq!(e.react(&s, 100, 0.12, 1), 18);
    assert_eq!(e.react(&s, 200, 0.62, 1), 15);
    assert_eq!(e.react(&s, 250, 0.42, 1), 15);
    assert_eq!(e.react(&s, 400, 0.42, 1), 16);
    assert_eq!(e.react(&s, 3000, 0., 0), 17);
}
#[test]
fn task_icons_are_embedded() {
    unsafe {
        let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        for id in [1usize, 101, 102, 103, 104] {
            for size in [16, 20, 24, 28, 32, 36, 40, 48, 64, 96, 128, 256] {
                let icon = LoadImageW(module, id as *const u16, IMAGE_ICON, size, size, 0);
                assert!(!icon.is_null(), "icon {id} at {size}px");
                DestroyIcon(icon);
            }
        }
    }
}
#[test]
#[ignore = "Requires Windows Explorer"]
fn desktop_jump_list() {
    // Test the shell links without registering tasks for the test executable.
    taskbar::set_tasks(&std::env::current_exe().unwrap()).unwrap();
}
#[test]
fn drag_matches_saved_mirror() {
    let screens = vec![
        (
            "left".into(),
            Area {
                x: -1280,
                y: 0,
                w: 1280,
                h: 720,
            },
        ),
        (
            "main".into(),
            Area {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            },
        ),
    ];
    let frame = image::RgbaImage::new(220, 220);
    for (x, expected) in [
        (-1200, true),
        (-710, false),
        (-60, true),
        (840, true),
        (850, false),
        (1650, false),
    ] {
        let drop = Area {
            x,
            y: 40,
            w: 220,
            h: 220,
        };
        let mut s = Settings {
            mirror_on_left: true,
            ..Default::default()
        };
        desktop::record(&mut s, drop, &screens, &frame);
        assert_eq!(desktop::drag_mirror(drop, &screens), expected);
        let monitor = screens
            .iter()
            .find(|(name, _)| name == &s.free_monitor)
            .unwrap()
            .1;
        assert_eq!(monitor.place(&s, &frame, (0, 0)).1, expected);
    }
}
#[test]
fn taskbar_signals() {
    let commands = taskbar::Commands::new().unwrap();
    for cmd in ["show", "mute", "visible", "exit"] {
        assert!(taskbar::send(cmd));
        assert_eq!(commands.pending().collect::<Vec<_>>(), [cmd]);
        assert_eq!(commands.pending().count(), 0);
    }
}
#[test]
fn saved_models_survive_source_changes() {
    let dir = std::path::PathBuf::from("target").join(format!(
        "test-library-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let original = dir.join("input.png");
    let mut s = Settings::default();
    s.set_path(0, original.to_string_lossy().into_owned());
    s.set_path(9, original.to_string_lossy().into_owned());
    s.set_path(14, original.to_string_lossy().into_owned());
    s.studio.reactions.push(model::Reaction {
        png: original.to_string_lossy().into_owned(),
        ..Default::default()
    });
    s.studio.lip = 2;
    std::fs::write(&original, include_bytes!("Idle.png")).unwrap();
    let a = library::snapshot(&dir, "Модель А", &s).unwrap();
    assert!(library::snapshot(&dir, " модель а ", &s).is_err());
    std::fs::write(&original, include_bytes!("Talking.png")).unwrap();
    let b = library::snapshot(&dir, "Модель Б", &s).unwrap();
    let loaded = library::list(&dir).unwrap();
    assert_eq!(loaded.len(), 2);
    let restored = loaded[1].apply(&s);
    assert_eq!(
        std::fs::read(&restored.studio.reactions[0].png).unwrap(),
        include_bytes!("Idle.png")
    );
    assert_eq!(Model::load(&restored).unwrap().frames.len(), 16);
    assert_eq!(loaded[1].apply(&Settings::default()).studio.lip, 2);
    assert_eq!(
        std::fs::read(loaded[1].apply(&s).paths()[9]).unwrap(),
        include_bytes!("Idle.png")
    );
    assert_eq!(loaded[0].name, "Модель Б");
    assert_eq!(
        std::fs::read(&loaded[1].apply(&s).idle_png).unwrap(),
        include_bytes!("Idle.png")
    );
    assert_eq!(
        std::fs::read(&b.apply(&s).idle_png).unwrap(),
        include_bytes!("Talking.png")
    );
    a.archive().unwrap();
    assert_eq!(library::list(&dir).unwrap().len(), 1);
    assert!(Model::load(&a.apply(&s)).is_ok());
}
pub fn click(ui: &impl ComponentHandle, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
}
#[test]
fn preview_at_display_resolution() {
    let mut source = image::RgbaImage::from_pixel(800, 400, image::Rgba([255, 0, 0, 0]));
    for (x, _, p) in source.enumerate_pixels_mut() {
        if x < 400 {
            *p = image::Rgba([0, 255, 0, 255]);
        }
    }
    let large = model::preview_pixels(&source, 632, 656, true);
    assert_eq!(large.dimensions(), (632, 316));
    assert_eq!(large.get_pixel(600, 150)[3], 255);
    assert!(large.pixels().all(|p| p[0] == 0));
    assert_eq!(
        model::preview_pixels(&source, 316, 100, false).dimensions(),
        (200, 100)
    );
}
#[test]
fn legacy_xml_and_animation() {
    let xml = r#"<Settings xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><Size>360</Size><FreeX>0.42</FreeX><Anchor>Free</Anchor><IdlePng>А &amp; Я.png</IdlePng></Settings>"#;
    let s: Settings = quick_xml::de::from_str(xml).unwrap();
    assert_eq!(s.idle_png, "А & Я.png");
    assert_eq!(s.size, 360);
    let restored: Settings =
        quick_xml::de::from_str(&quick_xml::se::to_string(&s).unwrap()).unwrap();
    assert_eq!(restored.free_x, 0.42);
    let mut anim = Animation::default();
    assert_eq!(anim.frame(&s, 1, 0., true), 0);
    assert_eq!(anim.frame(&s, 7000, 0., true), 2);
    assert_eq!(anim.frame(&s, 7010, 0.1, true), 1);
    assert_eq!(anim.frame(&s, 7250, 0., true), 0);
    let mut s = s;
    let screen = Area {
        x: -1920,
        y: -100,
        w: 1920,
        h: 1080,
    };
    let img = image::RgbaImage::new(360, 300);
    let drop = Area {
        x: -650,
        y: 120,
        w: 360,
        h: 300,
    };
    desktop::record(&mut s, drop, &[("display".into(), screen)], &img);
    assert_eq!(screen.place(&s, &img, (0, 0)).0, drop);
}
#[test]
fn mouth_and_decoration_composition() {
    let dir = Path::new("target").join(format!("studio-layers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Settings::default();
    for (id, x) in [(0, 0), (5, 1), (10, 2)] {
        let mut png = image::RgbaImage::new(3, 1);
        png.put_pixel(x, 0, image::Rgba([255, 0, 0, 255]));
        let file = dir.join(format!("{id}.png"));
        png.save(&file).unwrap();
        s.set_path(id, file.to_string_lossy().into_owned());
    }
    let alpha = |s: &Settings| {
        let m = Model::load(s).unwrap();
        [0, 5].map(|i| [0, 1, 2].map(|x| m.frames[i].get_pixel(x, 0)[3]))
    };
    assert_eq!(alpha(&s), [[255, 0, 255], [0, 255, 255]]);
    s.studio.layered = true;
    assert_eq!(alpha(&s), [[255, 0, 255], [255, 255, 255]]);
}
#[test]
fn layered_input() {
    let mut model = Model::load(&Settings::default()).unwrap();
    model.frames[0] = image::RgbaImage::from_pixel(80, 80, image::Rgba([255, 0, 0, 255]));
    let a = Area {
        x: 80,
        y: 80,
        w: 80,
        h: 80,
    };
    let pt = POINT { x: 90, y: 90 };
    unsafe {
        let mut lower = Overlay::new(true).unwrap();
        lower.render(&model, 0, a, false, true).unwrap();
        assert_eq!(WindowFromPoint(pt), lower.hwnd);
        {
            let mut child = Overlay::child(lower.hwnd).unwrap();
            assert!(child.attached(lower.hwnd));
            let client = child.client_area().unwrap();
            assert_eq!(client, Area { x: 0, y: 0, ..a });
            child.render(&model, 0, client, false, true).unwrap();
            assert_eq!(WindowFromPoint(pt), lower.hwnd);
            assert_eq!(desktop::bounds(child.hwnd), Some(a));
            child.hide();
            assert_eq!(IsWindowVisible(child.hwnd), 0);
            let moved = Area {
                x: 12,
                y: 8,
                w: 40,
                h: 40,
            };
            child.render(&model, 0, moved, true, false).unwrap();
            assert_eq!(
                desktop::bounds(child.hwnd),
                Some(Area {
                    x: 92,
                    y: 88,
                    ..moved
                })
            );
        }
        assert!(GetWindow(lower.hwnd, GW_CHILD).is_null());
        let mut passive = Overlay::new(false).unwrap();
        passive.render(&model, 0, a, false, true).unwrap();
        assert_eq!(WindowFromPoint(pt), lower.hwnd);
        let mut edit = Overlay::new(true).unwrap();
        edit.render(&model, 0, a, false, true).unwrap();
        assert_eq!(WindowFromPoint(pt), edit.hwnd);
        SendMessageW(edit.hwnd, WM_LBUTTONDOWN, 1, 0x000a000a);
        SendMessageW(edit.hwnd, WM_MOUSEMOVE, 1, 0x00140014);
        SendMessageW(edit.hwnd, WM_LBUTTONUP, 0, 0x000a000a);
        assert_eq!(desktop::bounds(edit.hwnd).unwrap().x, 90);
        drop(edit);
        assert_eq!(WindowFromPoint(pt), lower.hwnd);
    }
}
#[test]
#[ignore = "Requires an interactive Windows desktop"]
fn desktop_smoke() {
    run().unwrap();
}

#[test]
fn old_close_preferences() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(Settings::default().close_action, 1);
    for (old, expected) in [(0, 1), (1, 1), (2, 2)] {
        let s = Settings {
            close_action: old,
            ..Default::default()
        };
        std::fs::write(
            dir.path().join("settings.xml"),
            quick_xml::se::to_string(&s).unwrap(),
        )
        .unwrap();
        assert_eq!(
            Settings::read_from(dir.path(), false).unwrap().close_action,
            expected
        );
    }
}
#[test]
fn stale_stream_target() {
    let hwnd = Overlay::new(false).unwrap().hwnd;
    let err = Overlay::child(hwnd).err().expect("destroyed parent");
    assert_eq!(err, ERROR_INVALID_WINDOW_HANDLE);
}

// Run standalone, so the temporary target never competes with the input test.
#[test]
#[ignore = "Requires an interactive Windows desktop"]
fn stream_other_process() {
    const FLAG: &str = "VIVELY_TEST_TARGET";
    let deadline = Instant::now() + Duration::from_secs(10);
    if std::env::var_os(FLAG).is_some() {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Vively stream test"),
                WS_POPUP | WS_VISIBLE,
                80,
                80,
                240,
                160,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!hwnd.is_null());
            let mut msg: MSG = std::mem::zeroed();
            while IsWindow(hwnd) != 0 && Instant::now() < deadline {
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        return;
    }
    let mut host = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "tests::stream_other_process"])
        .env(FLAG, "1")
        .spawn()
        .unwrap();
    let target = loop {
        if let Some(t) = desktop::windows()
            .into_iter()
            .find(|t| t.pid == host.id() && t.title == "Vively stream test")
        {
            break t;
        }
        assert!(
            Instant::now() < deadline && host.try_wait().unwrap().is_none(),
            "test window missing"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let model = Model::load(&Settings::default()).unwrap();
    let mut layer = Overlay::child(target.handle).unwrap();
    assert!(layer.attached(target.handle));
    let client = layer.client_area().unwrap();
    let area = Area {
        x: client.w - 80,
        y: client.h - 80,
        w: 80,
        h: 80,
    };
    layer.render(&model, 0, area, false, true).unwrap();
    layer.render(&model, 1, area, false, false).unwrap();
    assert_eq!(
        desktop::bounds(layer.hwnd),
        Some(Area {
            x: 240,
            y: 160,
            w: 80,
            h: 80
        })
    );
    drop(layer);
    unsafe {
        PostMessageW(target.handle, WM_CLOSE, 0, 0);
    }
    assert!(host.wait().unwrap().success());
}
