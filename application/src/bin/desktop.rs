#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use aitutor::*;
use eframe::egui::{self, Color32 as C, RichText as T, Vec2};
use reqwest::blocking::{Client, Response};
use serde_json::json;
use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};
const GOLD: C = C::from_rgb(255, 181, 91);
const MINT: C = C::from_rgb(101, 231, 180);
const DIM: C = C::from_rgb(164, 179, 202);
const PANEL: C = C::from_rgb(27, 35, 49);
enum Task {
    Poll(i32, String),
    Book(String, i32),
    Cancel(i64),
    Release(i64),
    Stats(String),
    Threshold(String, f32),
    Read,
    Write(Vec<Lesson>),
}
enum Event {
    Rooms(Vec<Room>, i32),
    Frame(String, Option<egui::ColorImage>),
    Schedule(Vec<Lesson>),
    Message(String),
    Stats(String, Vec<(i32, i32, i64, i64)>),
}
fn checked(r: Response) -> anyhow::Result<Response> {
    if !r.status().is_success() {
        anyhow::bail!("{}", r.text()?)
    }
    Ok(r)
}
fn worker(rx: Receiver<Task>, tx: Sender<Event>, admin: bool) {
    let key = env(if admin { "ADMIN_KEY" } else { "DESKTOP_KEY" });
    let client = Client::builder()
        .timeout(Duration::from_secs(6))
        .build()
        .unwrap();
    let url = api();
    for task in rx {
        let send = |e| {
            let _ = tx.send(e);
        };
        let run = || -> anyhow::Result<()> {
            let post = |p: &str, b| -> anyhow::Result<()> {
                checked(
                    client
                        .post(format!("{url}/{p}"))
                        .bearer_auth(&key)
                        .json(&b)
                        .send()?,
                )?;
                Ok(())
            };
            match task {
                Task::Poll(m, name) => {
                    let rooms = checked(
                        client
                            .get(format!("{url}/rooms?minutes={m}"))
                            .bearer_auth(&key)
                            .send()?,
                    )?
                    .json()?;
                    send(Event::Rooms(rooms, m));
                    if admin && !name.is_empty() {
                        let frame = client
                            .get(format!("{url}/frame"))
                            .bearer_auth(&key)
                            .query(&[("room", &name)])
                            .send()
                            .ok()
                            .and_then(|r| r.error_for_status().ok())
                            .and_then(|r| r.bytes().ok())
                            .and_then(|b| image::load_from_memory(&b).ok())
                            .map(|img| {
                                let pixels = img.to_rgb8();
                                egui::ColorImage::from_rgb(
                                    [pixels.width() as usize, pixels.height() as usize],
                                    pixels.as_raw(),
                                )
                            });
                        send(Event::Frame(name, frame))
                    }
                }
                Task::Book(room, minutes) => {
                    post("bookings", json!({"room":room,"minutes":minutes}))?;
                    send(Event::Message("Бронь подтверждена".into()))
                }
                Task::Release(id) => {
                    post(&format!("release/{id}"), json!({}))?;
                    send(Event::Message("Бронь снята администратором".into()))
                }
                Task::Stats(room) => {
                    let rows = checked(
                        client
                            .get(format!("{url}/analytics"))
                            .bearer_auth(&key)
                            .query(&[("room", &room)])
                            .send()?,
                    )?
                    .json()?;
                    send(Event::Stats(room, rows))
                }
                Task::Cancel(id) => {
                    checked(
                        client
                            .delete(format!("{url}/bookings/{id}"))
                            .bearer_auth(&key)
                            .send()?,
                    )?;
                    send(Event::Message("Бронь отменена. Пауза 5 минут.".into()))
                }
                Task::Threshold(room, threshold) => {
                    post("threshold", json!({"room":room,"threshold":threshold}))?;
                    send(Event::Message("Порог сохранён".into()))
                }
                Task::Read => send(Event::Schedule(
                    checked(
                        client
                            .get(format!("{url}/schedule"))
                            .bearer_auth(&key)
                            .send()?,
                    )?
                    .json()?,
                )),
                Task::Write(entries) => {
                    post("schedule", json!({"entries":entries}))?;
                    send(Event::Message("Расписание синхронизировано".into()))
                }
            }
            Ok(())
        };
        if let Err(e) = run() {
            send(Event::Message(format!("Ошибка · {e}")))
        }
    }
}
struct Desk {
    tx: Sender<Task>,
    rx: Receiver<Event>,
    admin: bool,
    rooms: Vec<Room>,
    entries: Vec<Lesson>,
    tab: usize,
    selected: String,
    term: String,
    free: bool,
    minutes: i32,
    loaded: i32,
    threshold: f32,
    texture: Option<egui::TextureHandle>,
    last: Instant,
    online: Option<Instant>,
    message: String,
    confirm: bool,
    release: Option<(i64, String, bool)>,
    level: String,
    stats: Vec<(i32, i32, i64, i64)>,
    scope: String,
}
include!("../views.rs");
fn stamp(n: i32) -> String {
    format!("{:02}:{:02}", n / 60, n % 60)
}
fn text(s: &str) -> T {
    T::new(s).color(DIM).size(14.)
}
impl Desk {
    fn send(&self, t: Task) {
        let _ = self.tx.send(t);
    }
    fn update_now(&mut self) {
        self.last = Instant::now() - Duration::from_secs(5);
    }
    fn list(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.term)
                    .hint_text("Кабинет или корпус")
                    .desired_width(210.),
            );
            ui.checkbox(&mut self.free, "Только свободные");
            ui.separator();
            ui.label("На");
            ui.add(
                egui::DragValue::new(&mut self.minutes)
                    .range(1..=180)
                    .suffix(" мин"),
            );
        });
        ui.add_space(18.);
        let live =
            self.online.is_some_and(|t| t.elapsed().as_secs() < 5) && self.minutes == self.loaded;
        let wait = self.rooms.first().map_or(0, |r| r.wait_seconds);
        if wait > 0 {
            ui.colored_label(
                GOLD,
                format!("До следующей брони {}:{:02}", wait / 60, wait % 60),
            );
        }
        let current = self.rooms.iter().find(|r| r.mine.is_some()).cloned();
        if let Some(r) = &current {
            ui.horizontal(|ui| {
                ui.colored_label(
                    GOLD,
                    format!(
                        "Ваша бронь · {} до {}. Для новой брони отмените текущую.",
                        r.name,
                        r.booking.as_deref().unwrap_or("—")
                    ),
                );
                if self.free
                    && ui.button("Отменить бронь").clicked()
                    && let Some(id) = r.mine
                {
                    self.release = Some((id, r.name.clone(), false));
                    self.update_now();
                }
            });
            ui.add_space(12.);
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for r in self.rooms.clone() {
                if (self.free && !r.free)
                    || !format!("{} {}", r.name, r.campus)
                        .to_lowercase()
                        .contains(&self.term.to_lowercase())
                {
                    continue;
                }
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(18)
                    .corner_radius(12)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(142.);
                                ui.label(T::new(&r.name).size(24.).strong());
                                let (status, color) = if !live {
                                    ("Обновление", DIM)
                                } else if r.free {
                                    ("Свободно", MINT)
                                } else if r.stale {
                                    ("Нет сигнала", GOLD)
                                } else {
                                    ("Недоступно", GOLD)
                                };
                                ui.label(T::new(status).color(color));
                            });
                            ui.vertical(|ui| {
                                ui.set_width((ui.available_width() - 185.).max(200.));
                                ui.label(r.lesson.as_deref().unwrap_or("Сейчас нет занятия"));
                                ui.label(text(&format!(
                                    "Далее   {}",
                                    r.next_lesson.as_deref().unwrap_or("—")
                                )));
                                ui.label(text(&format!(
                                    "Камера   {}    ·    Бронь   {}",
                                    match r.camera {
                                        Some(1) => "1 · человек",
                                        Some(_) => "0 · пусто",
                                        _ if r.stale => "нет сигнала",
                                        _ if r.fault.is_some() => status(&r).0,
                                        _ => "—",
                                    },
                                    r.booking.as_deref().unwrap_or("—")
                                )));
                            });
                            ui.vertical(|ui| {
                                if let Some(id) = r.mine {
                                    if ui.button("Отменить бронь").clicked() {
                                        self.release = Some((id, r.name.clone(), false));
                                        self.update_now()
                                    }
                                } else if ui
                                    .add_enabled(
                                        live && r.free && current.is_none() && wait == 0,
                                        egui::Button::new("Забронировать")
                                            .min_size(Vec2::new(144., 34.)),
                                    )
                                    .clicked()
                                {
                                    self.send(Task::Book(r.name.clone(), self.minutes));
                                    self.update_now()
                                }
                                if self.admin && ui.link("Открыть камеру").clicked() {
                                    self.select(&r)
                                }
                            });
                        });
                    });
                ui.add_space(10.);
            }
            if self.rooms.is_empty() {
                ui.label("Загрузите расписание для добавления кабинетов.");
            }
        });
    }
    fn select(&mut self, r: &Room) {
        self.selected = r.name.clone();
        self.threshold = r.threshold;
        self.tab = 1;
        self.texture = None;
        self.update_now()
    }
    fn cameras(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for r in self.rooms.clone() {
                if ui
                    .selectable_label(self.selected == r.name, &r.name)
                    .clicked()
                {
                    self.select(&r)
                }
            }
        });
        ui.add_space(18.);
        ui.horizontal_top(|ui| {
            let side = (ui.available_width() - 330.)
                .min(ui.available_height() - 10.)
                .clamp(210., 640.);
            ui.allocate_ui(Vec2::splat(side), |ui| {
                if let Some(tex) = &self.texture {
                    ui.image((tex.id(), Vec2::splat(side)));
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(text("Нет свежего кадра"));
                    });
                }
            });
            ui.vertical(|ui| {
                if let Some(r) = self.rooms.iter().find(|r| r.name == self.selected) {
                    ui.heading(&r.name);
                    ui.label(
                        T::new(if r.stale || r.fault.is_some() {
                            status(r).0
                        } else {
                            match r.camera {
                                Some(1) => "1   Человек в кадре",
                                Some(_) => "0   Пусто",
                                _ => "Нет данных",
                            }
                        })
                        .color(GOLD)
                        .size(18.),
                    );
                    ui.add_space(12.);
                    ui.label("Уверенность детектора");
                    ui.add(
                        egui::ProgressBar::new(r.confidence.unwrap_or_default())
                            .fill(MINT)
                            .show_percentage(),
                    );
                    ui.add_space(24.);
                    ui.label("Порог класса person");
                    ui.add(egui::Slider::new(&mut self.threshold, 0.1..=0.95).fixed_decimals(2));
                    if ui.button("Применить").clicked() {
                        self.send(Task::Threshold(self.selected.clone(), self.threshold))
                    }
                    ui.label(text("2 кадра для входа · 4 для выхода"));
                } else {
                    ui.label("Выберите аудиторию");
                }
            });
        });
    }
    fn timetable(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Обновить из БД").clicked() {
                self.send(Task::Read)
            }
            if self.admin {
                if ui.button("+ Занятие").clicked() {
                    self.entries.push(Lesson {
                        weekday: 1,
                        start_min: 540,
                        end_min: 620,
                        ..Default::default()
                    })
                }
                if ui.button("Сохранить неделю").clicked() {
                    self.confirm = true
                }
            }
        });
        if self.confirm {
            ui.horizontal(|ui| {
                ui.colored_label(GOLD, "Заменить всё недельное расписание?");
                if ui.button("Да").clicked() {
                    self.send(Task::Write(self.entries.clone()));
                    self.confirm = false
                }
                if ui.button("Назад").clicked() {
                    self.confirm = false
                }
            });
        }
        ui.label(text("День 1–7 от понедельника · начало и конец по Алматы"));
        let mut del = None;
        egui::ScrollArea::both().show(ui, |ui| {
            ui.add_enabled_ui(self.admin, |ui| {
                egui::Grid::new("week")
                    .striped(true)
                    .min_col_width(86.)
                    .spacing([12., 12.])
                    .show(ui, |ui| {
                        for s in [
                            "Кабинет",
                            "День",
                            "Начало",
                            "Конец",
                            "Занятие",
                            "Преподаватель",
                            "",
                        ] {
                            ui.add_sized(
                                [
                                    match s {
                                        "Занятие" => 185.,
                                        "Преподаватель" => 175.,
                                        _ => 88.,
                                    },
                                    28.,
                                ],
                                egui::Label::new(T::new(s).strong()),
                            );
                        }
                        ui.end_row();
                        for (i, l) in self.entries.iter_mut().enumerate() {
                            ui.add(egui::TextEdit::singleline(&mut l.room).desired_width(82.));
                            ui.add(egui::DragValue::new(&mut l.weekday).range(1..=7));
                            for n in [&mut l.start_min, &mut l.end_min] {
                                ui.add(
                                    egui::DragValue::new(n)
                                        .range(0..=1440)
                                        .custom_formatter(|x, _| stamp(x as i32))
                                        .custom_parser(|s| {
                                            let (h, m) = s.split_once(':')?;
                                            let m = m.parse::<u32>().ok()?;
                                            if m >= 60 {
                                                return None;
                                            }
                                            Some(h.parse::<f64>().ok()? * 60. + m as f64)
                                        }),
                                );
                            }
                            ui.add(egui::TextEdit::singleline(&mut l.subject).desired_width(170.));
                            ui.add(egui::TextEdit::singleline(&mut l.teacher).desired_width(155.));
                            if ui.button("Удалить").clicked() {
                                del = Some(i)
                            }
                            ui.end_row();
                        }
                    });
            });
        });
        if let Some(i) = del {
            self.entries.remove(i);
        }
    }
}
impl eframe::App for Desk {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(120));
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Event::Rooms(rows, m) => {
                    self.rooms = rows;
                    self.loaded = m;
                    self.online = Some(Instant::now())
                }
                Event::Frame(n, pic) if self.selected == n => {
                    self.texture = pic.map(|p| ctx.load_texture("camera", p, Default::default()))
                }
                Event::Schedule(v) => {
                    self.entries = v;
                    self.confirm = false;
                    self.message = "Расписание загружено".into()
                }
                Event::Stats(room, rows) if room == self.scope => self.stats = rows,
                Event::Message(s) => self.message = s,
                _ => {}
            }
        }
        if self.last.elapsed().as_millis() > if self.tab == 1 { 550 } else { 1800 } {
            self.last = Instant::now();
            self.send(Task::Poll(
                self.minutes,
                if self.tab == 1 {
                    self.selected.clone()
                } else {
                    String::new()
                },
            ))
        }
        let live = self.online.is_some_and(|t| t.elapsed().as_secs() < 5);
        if !live {
            self.texture = None
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(C::from_rgb(15, 21, 32))
                    .inner_margin(26),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(T::new("Айтутор").size(23.).strong().color(GOLD));
                    ui.add_space(28.);
                    for (i, s) in [
                        "Аудитории",
                        "Камеры",
                        "Расписание",
                        "Карта",
                        "Брони",
                        "Аналитика",
                    ]
                    .iter()
                    .enumerate()
                    {
                        if (i == 1 || i >= 4) && !self.admin {
                            continue;
                        }
                        if ui
                            .selectable_label(i == self.tab, T::new(*s).size(16.))
                            .clicked()
                        {
                            self.tab = i;
                            self.update_now();
                            if i == 5 {
                                self.send(Task::Stats(self.scope.clone()));
                            } else if i == 2 {
                                self.send(Task::Read)
                            } else if i == 1
                                && self.selected.is_empty()
                                && let Some(r) = self.rooms.first().cloned()
                            {
                                self.select(&r)
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.colored_label(
                            if live { MINT } else { GOLD },
                            if live {
                                "Онлайн"
                            } else {
                                "Нет связи"
                            },
                        );
                        ui.label(text(
                            &(chrono::Utc::now() + chrono::Duration::hours(5))
                                .format("Алматы  %H:%M")
                                .to_string(),
                        ));
                    });
                });
                ui.add_space(12.);
                ui.separator();
                ui.add_space(14.);
                if !self.message.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(GOLD, &self.message);
                        if ui.small_button("×").clicked() {
                            self.message.clear()
                        }
                    });
                    ui.add_space(10.);
                }
                if let Some((id, room, force)) = self.release.clone() {
                    egui::Modal::new("release".into()).show(ctx, |ui| {
                        ui.heading(format!("Снять бронь №{id} · {room}?"));
                        ui.label(if force {
                            "Административное снятие. Паузы для владельца нет."
                        } else {
                            "Новую бронь можно будет оформить через 5 минут."
                        });
                        ui.label("Камера и расписание продолжат действовать.");
                        ui.horizontal(|ui| {
                            if ui.button("Оставить").clicked() {
                                self.release = None
                            }
                            if ui
                                .add_enabled(live, egui::Button::new("Снять бронь"))
                                .clicked()
                            {
                                self.send(if force {
                                    Task::Release(id)
                                } else {
                                    Task::Cancel(id)
                                });
                                self.release = None;
                                self.update_now()
                            }
                        });
                    });
                }
                match self.tab {
                    0 => self.list(ui),
                    1 => self.cameras(ui),
                    3 => self.map(ui, live),
                    4 => self.manage(ui, live),
                    5 => self.chart(ui),
                    _ => self.timetable(ui),
                }
            });
    }
}
fn main() -> eframe::Result {
    dotenvy::dotenv().ok();
    let admin = std::env::args().any(|a| a == "--admin");
    let (tx, jobs) = mpsc::channel();
    let (out, rx) = mpsc::channel();
    std::thread::spawn(move || worker(jobs, out, admin));
    eframe::run_native(
        "Айтутор",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1080., 720.])
                .with_min_inner_size([870., 540.]),
            ..Default::default()
        },
        Box::new(move |cc| {
            let mut style = (*cc.egui_ctx.style()).clone();
            style.visuals = egui::Visuals::dark();
            style.spacing.button_padding = Vec2::new(12., 8.);
            style.spacing.item_spacing = Vec2::new(9., 8.);
            for id in [egui::TextStyle::Body, egui::TextStyle::Button] {
                style
                    .text_styles
                    .insert(id, egui::FontId::proportional(15.));
            }
            style.visuals.selection.bg_fill = C::from_rgb(29, 79, 78);
            cc.egui_ctx.set_style(style);
            Ok(Box::new(Desk {
                tx,
                rx,
                admin,
                rooms: vec![],
                entries: vec![],
                tab: 0,
                selected: String::new(),
                term: String::new(),
                free: false,
                minutes: 80,
                loaded: 0,
                threshold: 0.45,
                texture: None,
                last: Instant::now() - Duration::from_secs(4),
                online: None,
                message: String::new(),
                confirm: false,
                release: None,
                level: String::new(),
                stats: vec![],
                scope: String::new(),
            }))
        }),
    )
}
