#![windows_subsystem = "windows"]
// Reuse Vively's window enumeration and real layered overlay implementation.
mod capture_test_window;
#[allow(dead_code)]
mod desktop;
#[cfg(test)]
#[allow(dead_code)]
mod library;
#[allow(dead_code)]
mod model;
mod wgc;

use capture_test_window::TestWindow;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode};
use std::{
    sync::mpsc::{channel, TryRecvError},
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::WindowsAndMessaging::IsIconic;

slint::slint! {
import {ScrollView} from "std-widgets.slint";
component Button inherits Rectangle {
    in property<string> label;
    in property<bool> primary;
    callback clicked();
    height:38px;border-radius:9px;
    background:primary ? (hit.has-hover ? #53dfc7 : #28ceb3) : (hit.has-hover ? #303947 : #222832);
    Text {text:root.label;horizontal-alignment:center;vertical-alignment:center;color:root.primary ? #101216 : #eceef2;font-weight:600;}
    hit:=TouchArea {mouse-cursor:pointer;clicked=>{root.clicked();}}
}
export component Lab inherits Window {
    title:"Vively · Проверка захвата окна";
    preferred-width:760px;preferred-height:570px;min-width:560px;min-height:400px;
    background:#101216;default-font-size:13px;
    in property<[string]> titles;
    in property<image> frame;
    in property<string> source:"Источник не выбран";
    in property<string> status:"Обработка на этом компьютере";
    in property<string> report;
    in property<bool> active;
    in property<bool> test;
    in property<bool> has-frame;
    in-out property<bool> picking;
    callback action(int);
    VerticalLayout {
        padding:18px;spacing:12px;
        HorizontalLayout {height:38px;spacing:8px;
            Text {text:"Vively";color:#28ceb3;font-weight:700;font-size:23px;vertical-alignment:center;}
            Text {text:"Захват окна";color:#eceef2;font-size:18px;vertical-alignment:center;horizontal-stretch:1;}
            Button {width:112px;label:"Самотест";clicked=>{root.action(-1);}}
            Button {primary:true;width:136px;label:"Выбрать окно";clicked=>{root.action(-2);}}
            if root.active: Button {width:72px;label:"Стоп";clicked=>{root.action(-3);}}
        }
        Rectangle {height:24px;
            Text {x:0;width:parent.width - 80px;text:root.source;color:#eceef2;overflow:elide;vertical-alignment:center;}
            Text {x:parent.width - 78px;width:78px;text:"WGC  /  D3D11";color:#8b93a1;vertical-alignment:center;font-size:11px;}
        }
        Rectangle {background:#080a0d;border-color:#2a303b;border-width:1px;border-radius:12px;vertical-stretch:1;
            if root.has-frame: Image {source:root.frame;image-fit:contain; x:6px;y:6px;width:parent.width - 12px;height:parent.height - 12px;}
            if !root.has-frame: Text {text:root.active ? "Ожидание кадра…" : "Выберите окно игры или запустите самотест";color:#9ba6b7;horizontal-alignment:center;vertical-alignment:center;font-size:16px;}
        }
        if root.test: HorizontalLayout {height:22px;spacing:8px;
            for name[i] in ["Рисунок окна","Оверлей Vively","Дочернее","DirectComposition","Другой процесс"]: HorizontalLayout {
                spacing:6px;
                VerticalLayout {alignment:center; Rectangle {width:10px;height:10px;border-radius:3px;background:[rgb(32,238,64),#ff14dc,#ffdf00,#2060ff,#0feef5][i];}}
                Text {text:name;color:#eceef2;font-size:12px;vertical-alignment:center;}
            }
        }
        Text {text:root.test ? root.report : "Сравните этот кадр с игрой. Если аватар виден только в игре, WGC его не захватил.";color:#b4becb;height:36px;wrap:word-wrap;vertical-alignment:center;}
        Text {text:root.status;height:34px;color:#28ceb3;wrap:word-wrap;vertical-alignment:center;}
    }
    if root.picking: Rectangle {
        background:#000000aa;
        TouchArea {clicked=>{root.picking=false;}}
        Rectangle {width:min(580px,parent.width - 42px);height:parent.height - 60px;background:#16191f;border-radius:12px;
            TouchArea{}
            VerticalLayout {padding:14px;spacing:8px;
                HorizontalLayout {height:38px;spacing:6px;
                    Text {text:"Выбор окна";color:#eceef2;font-size:18px;font-weight:600;vertical-alignment:center;horizontal-stretch:1;}
                    Button {label:"Обновить";width:96px;clicked=>{root.action(-2);}}
                    Button {label:"Отмена";width:80px;clicked=>{root.picking=false;}}
                }
                if root.titles.length==0: Text {text:"Нет доступных окон";color:#eceef2;}
                scroll:=ScrollView {
                    VerticalLayout {width:scroll.visible-width;alignment:start;spacing:4px;
                        for title[i] in root.titles: Rectangle {height:38px;border-radius:7px;background:row.has-hover ? #263c3c : #202530;
                            Text {x:10px;width:parent.width - 20px;text:title;color:#eceef2;overflow:elide;vertical-alignment:center;}
                            row:=TouchArea{mouse-cursor:pointer;clicked=>{root.action(i);}}
                        }
                    }
                }
            }
        }
    }
}
}

struct Live {
    stream: wgc::Stream,
    target: desktop::Target,
    control: Option<TestWindow>,
    last: Instant,
    count: u64,
}

fn stop(ui: &Lab, live: &mut Option<Live>, message: &str) {
    *live = None;
    ui.set_frame(slint::Image::default());
    ui.set_active(false);
    ui.set_has_frame(false);
    ui.set_test(false);
    ui.set_source("Источник не выбран".into());
    ui.set_status(message.into());
}

fn run() -> Result<(), slint::PlatformError> {
    let ui = Lab::new()?;
    let (sender, commands) = channel();
    ui.on_action(move |i| {
        let _ = sender.send(i);
    });
    let auto = std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--self-test");
    let mut windows: Vec<desktop::Target> = vec![];
    let mut live: Option<Live> = None;
    let weak = ui.as_weak();
    let timer = Timer::default();
    let begin = Instant::now();
    timer.start(TimerMode::Repeated, Duration::from_millis(50), move || {
        let Some(ui) = weak.upgrade() else { return };
        if auto && begin.elapsed() > Duration::from_secs(8) {
            let _ = std::fs::write(
                "target/wgc-test.txt",
                format!("TIMEOUT {}", ui.get_status()),
            );
            let _ = slint::quit_event_loop();
            return;
        }
        while let Ok(i) = commands.try_recv() {
            if auto && i != -1 {
                continue;
            }
            if i == -2 {
                windows = desktop::windows();
                windows.sort_by_key(|t| t.title.to_lowercase());
                let titles = windows
                    .iter()
                    .map(|t| SharedString::from(t.title.as_str()))
                    .collect::<Vec<_>>();
                ui.set_titles(ModelRc::from(titles.as_slice()));
                ui.set_picking(true);
                continue;
            }
            ui.set_picking(false);
            stop(&ui, &mut live, "Захват остановлен");
            if i == -3 {
                continue;
            }
            let (target, control) = if i == -1 {
                match TestWindow::new() {
                    Ok(t) => (
                        desktop::Target {
                            handle: t.hwnd,
                            pid: std::process::id(),
                            title: "Самотест · пять слоёв".into(),
                            ..Default::default()
                        },
                        Some(t),
                    ),
                    Err(e) => {
                        ui.set_status(e.into());
                        continue;
                    }
                }
            } else {
                let Some(t) = windows.get(i as usize) else {
                    continue;
                };
                if desktop::candidate(t.handle) != Some(t.pid) {
                    ui.set_status("Окно недоступно. Обновите список.".into());
                    continue;
                }
                (t.clone(), None)
            };
            ui.set_test(control.is_some());
            ui.set_active(true);
            ui.set_source(target.title.clone().into());
            ui.set_report("Сравниваем слои…".into());
            ui.set_status("Запуск Windows Graphics Capture…".into());
            live = Some(Live {
                stream: wgc::start(target.handle as usize),
                target,
                control,
                last: Instant::now(),
                count: 0,
            });
        }
        let Some(state) = live.as_mut() else { return };
        if let Some(t) = &mut state.control {
            if let Err(e) = t.update() {
                stop(&ui, &mut live, &e);
                return;
            }
        } else if desktop::candidate(state.target.handle) != Some(state.target.pid) {
            if unsafe { IsIconic(state.target.handle) } != 0 {
                ui.set_status("Окно свёрнуто. Разверните его для продолжения.".into());
                return;
            }
            stop(&ui, &mut live, "Окно закрыто или недоступно");
            return;
        }
        match state.stream.frames.try_recv() {
            Ok(Ok(shot)) => {
                state.last = Instant::now();
                state.count += 1;
                ui.set_frame(model::ui_image(&shot.pixels));
                ui.set_has_frame(true);
                let mut status = format!(
                    "{} × {}   ·   Кадр {}   ·   Предпросмотр до 10 кадров/с",
                    shot.size.0, shot.size.1, state.count
                );
                if let Some(t) = &state.control {
                    status.push_str(&format!("   ·   {}", t.check_input()));
                    ui.set_report(t.report(&shot.pixels).into());
                    if !t.note.is_empty() {
                        status = t.note.clone();
                    }
                }
                ui.set_status(status.into());
                if auto && state.count >= 14 {
                    let _ = shot.pixels.save("target/wgc-raw.png");
                    if let Ok(screen) = ui.window().take_snapshot() {
                        let _ = image::save_buffer(
                            "target/wgc-ui.png",
                            screen.as_bytes(),
                            screen.width(),
                            screen.height(),
                            image::ColorType::Rgba8,
                        );
                    }
                    let _ = std::fs::write(
                        "target/wgc-test.txt",
                        format!("{} | {}", ui.get_report(), ui.get_status()),
                    );
                    let _ = slint::quit_event_loop();
                }
            }
            Ok(Err(e)) => stop(&ui, &mut live, &format!("Ошибка WGC: {e}")),
            Err(TryRecvError::Disconnected) => stop(&ui, &mut live, "Поток остановлен"),
            Err(TryRecvError::Empty) => {
                if state.last.elapsed() > Duration::from_secs(2) {
                    ui.set_status(
                        "Нет новых кадров. Проверьте, что окно открыто и изображение меняется."
                            .into(),
                    )
                }
            }
        }
    });
    if auto {
        ui.invoke_action(-1);
    }
    ui.run()
}
fn main() {
    if std::env::args_os().nth(1).is_some_and(|s| s == "--probe") {
        let _ = capture_test_window::run_probe();
        return;
    }

    if let Err(e) = run() {
        desktop::alert(&e.to_string())
    }
}
