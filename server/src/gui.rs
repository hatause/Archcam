use super::*;
mod service;
use eframe::egui::{self, Color32 as C, RichText as T, Ui, Vec2};
use service::*;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
const BG: C = C::from_rgb(242, 246, 244);
const INK: C = C::from_rgb(22, 49, 51);
const SIDE: C = C::from_rgb(18, 47, 47);
const GREEN: C = C::from_rgb(10, 109, 83);
const MINT: C = C::from_rgb(143, 230, 194);
const GREY: C = C::from_rgb(85, 107, 107);
const AMBER: C = C::from_rgb(161, 85, 18);
const RED: C = C::from_rgb(170, 56, 50);
const NAV: [&str; 6] = [
    "Аудитории",
    "Камеры",
    "Расписание",
    "Брони",
    "Аналитика",
    "Сервисы",
];
#[derive(Default)]
pub(crate) struct Preview {
    pub name: String,
    pub frame: Option<(i64, Vec<u8>)>,
}
#[derive(Default)]
struct Desk {
    worker: Option<std::thread::JoinHandle<()>>,
    sender: Option<mpsc::Sender<Job>>,
    rx: Option<mpsc::Receiver<Update>>,
    robot: Robot,
    auto_bot: bool,
    data: Option<Box<View>>,
    tab: usize,
    message: String,
    ask: Option<(String, Job)>,
    filter: String,
    free: bool,
    campus: String,
    minutes: i64,
    room: String,
    input: String,
    threshold: f64,
    texture: Option<(Instant, egui::TextureHandle)>,
    table: Vec<Lesson>,
    ver: i64,
    dirty: bool,
    file: String,
    report: String,
    scope: String,
    heat: Heat,
}
fn body(ui: &mut Ui, s: impl Into<String>) {
    ui.label(T::new(s).size(14.).color(GREY));
}
fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(C::WHITE)
        .corner_radius(13)
        .inner_margin(16)
}
fn primary(ui: &mut Ui, s: &str) -> bool {
    ui.add(egui::Button::new(T::new(s).color(C::WHITE)).fill(GREEN))
        .clicked()
}
fn stamp(t: i64) -> String {
    format!("{:02}:{:02}", t / 60, t % 60)
}
fn local(view: &View, t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .unwrap()
        .with_timezone(&view.d.timezone.parse::<chrono_tz::Tz>().unwrap())
        .format("%d.%m %H:%M")
        .to_string()
}
fn status(r: &Room) -> (&'static str, C) {
    match r.status.as_str() {
        "occupied" => ("Занято", RED),
        "empty" => ("Пусто", GREEN),
        _ => ("Нет сигнала", GREY),
    }
}
impl Desk {
    fn start(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let (tx, jobs) = mpsc::channel();
        let (out, rx) = mpsc::channel();
        self.worker = Some(spawn(jobs, out));
        self.sender = Some(tx);
        self.rx = Some(rx);
        self.message = "Запуск Rust API и камер…".into();
        self.auto_bot = true;
    }
    fn send(&self, j: Job) {
        if let Some(tx) = &self.sender {
            let _ = tx.send(j);
        }
    }
    fn stop(&mut self) {
        self.robot.stop();
        self.send(Job::Stop);
        self.sender = None;
        self.rx = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.data = None;
        self.texture = None;
        self.tab = 5;
        self.message = "Сервер остановлен".into();
    }
    fn events(&mut self, ctx: &egui::Context) {
        self.robot.tick();
        while let Some(Ok(ev)) = self.rx.as_ref().map(|r| r.try_recv()) {
            match ev {
                Update::View(view) => {
                    if self.auto_bot {
                        self.auto_bot = false;
                        self.message = "Сервер готов".into();
                        self.robot.start();
                    }
                    if self.tab == 2 && !self.dirty && self.ver != view.version {
                        self.send(Job::Read)
                    }
                    self.data = Some(view)
                }
                Update::Text(s) if !s.is_empty() => self.message = s,
                Update::Offline(s) => {
                    self.stop();
                    self.message = s;
                    break;
                }
                Update::Table(v, t) => {
                    self.ver = v;
                    self.table = t;
                    self.dirty = false
                }
                Update::Report(s) => {
                    self.message = s.lines().next().unwrap_or("").into();
                    self.report = s
                }
                Update::Heat(s, h) if s == self.scope => self.heat = h,
                Update::Picture(name, frame, _permit) if self.tab == 1 && name == self.room => {
                    self.texture = Some((
                        Instant::now(),
                        ctx.load_texture(
                            "live",
                            egui::ColorImage::from_rgb([640, 640], &frame),
                            Default::default(),
                        ),
                    ))
                }
                _ => {}
            }
        }
    }
    fn choose(&mut self, v: &View, name: String) {
        self.input = String::new();
        self.threshold = env("THRESHOLD", "0.45").parse().unwrap_or(0.45);
        if let Some((_, input, th)) = v.inputs.iter().find(|s| s.0 == name) {
            self.input = input.clone();
            self.threshold = *th
        }
        self.room = name.clone();
        self.texture = None;
        self.tab = 1;
        self.send(Job::Preview(name));
    }
    fn navigate(&mut self, n: usize) {
        if self.tab == 1 && n != 1 {
            self.texture = None;
            self.send(Job::Preview(String::new()))
        }
        self.tab = n;
        match n {
            1 => {
                if let Some(view) = self.data.take() {
                    let name = if self.room.is_empty() {
                        view.d.rooms[0].name.clone()
                    } else {
                        self.room.clone()
                    };
                    self.choose(&view, name);
                    self.data = Some(view)
                }
            }
            2 if !self.dirty => self.send(Job::Read),
            4 => self.send(Job::Stats(self.scope.clone())),
            _ => {}
        }
    }
    fn services(&mut self, ui: &mut Ui) {
        let online = self.data.is_some();
        for (name, label, running) in [
            (
                "Сервер Rust",
                if online {
                    "Работает"
                } else {
                    "Остановлен"
                },
                online,
            ),
            ("Telegram", self.robot.status.as_str(), self.robot.running()),
        ]
        .map(|(a, b, c)| (a, b.to_owned(), c))
        {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.heading(name);
                        body(ui, label);
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if name == "Telegram" {
                            if running {
                                if ui.button("Остановить бота").clicked() {
                                    self.robot.stop()
                                }
                            } else if ui
                                .add_enabled(online, egui::Button::new("Запустить бота"))
                                .clicked()
                            {
                                self.robot.start()
                            }
                        } else if running {
                            if ui.button("Остановить сервер").clicked() {
                                self.ask = Some((
                                    "Остановить сервер, камеры и Telegram? Брони останутся в базе."
                                        .into(),
                                    Job::Stop,
                                ))
                            }
                        } else if ui
                            .add_enabled(
                                self.worker.is_none(),
                                egui::Button::new("Запустить сервер"),
                            )
                            .clicked()
                        {
                            self.start()
                        }
                    });
                });
            });
            ui.add_space(8.);
        }
        ui.hyperlink_to(
            "Открыть табло аудиторий",
            env("CAMPUS_URL", "http://127.0.0.1:8090"),
        );
        if let Some(link) = telegram_link() {
            ui.hyperlink_to("Открыть Telegram", link);
        }
        ui.add_space(16.);
        body(
            ui,
            "При закрытии окна сервер, камеры и запущенный здесь бот остановятся.",
        );
        body(
            ui,
            "Для Telegram укажите TELOXIDE_TOKEN и свой числовой SUPERUSER_ID в .env. Для ссылки на бота добавьте его имя в TELEGRAM_BOT_USERNAME. Сохраните файл и перезапустите archCam.",
        );
        #[cfg(windows)]
        if ui.button("Настроить Telegram (.env)").clicked() {
            let _ = std::process::Command::new("notepad.exe")
                .arg(".env")
                .spawn();
        }
    }
    fn overview(&mut self, ui: &mut Ui, v: &View) {
        let t = v.d.clock;
        let tz = v.d.timezone.parse::<chrono_tz::Tz>().unwrap();
        let date = chrono::DateTime::from_timestamp(t, 0)
            .unwrap()
            .with_timezone(&tz);
        let day = date.weekday().number_from_monday() as i64;
        let m = (date.hour() * 60 + date.minute()) as i64;
        let current = |name: &str| {
            v.bookings
                .iter()
                .find(|b| b.room == name && b.starts <= t && t < b.ends)
        };
        let lesson = |name: &str| {
            v.d.lessons
                .iter()
                .find(|l| l.room == name && l.weekday == day && l.start_min <= m && m < l.end_min)
        };
        let available = |r: &Room| {
            r.status == "empty" && current(&r.name).is_none() && lesson(&r.name).is_none()
        };
        let free = v.d.rooms.iter().filter(|r| available(r)).count();
        let unknown = v.d.rooms.iter().filter(|r| r.status == "unknown").count();
        ui.columns(3, |cols| {
            for (i, (s, n, color)) in [
                ("Свободно сейчас", free, GREEN),
                ("Активные брони", v.bookings.len(), AMBER),
                ("Без сигнала", unknown, GREY),
            ]
            .into_iter()
            .enumerate()
            {
                card().show(&mut cols[i], |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(T::new(n.to_string()).size(29.).strong().color(color));
                        body(ui, s);
                    });
                });
            }
        });
        ui.add_space(10.);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Номер аудитории")
                    .desired_width(145.),
            );
            ui.selectable_value(&mut self.campus, String::new(), "Все");
            for b in &v.d.buildings {
                ui.selectable_value(&mut self.campus, b.clone(), format!("Корпус {b}"));
            }
            ui.checkbox(&mut self.free, "Свободные");
            ui.label("Бронь");
            ui.add(
                egui::DragValue::new(&mut self.minutes)
                    .range(num("MIN_MIN", 10)..=num("MAX_MIN", 180))
                    .speed(1)
                    .suffix(" мин"),
            );
        });
        let mine = v.bookings.iter().find(|b| b.owner == v.d.user.id);
        if let Some(b) = mine {
            ui.horizontal(|ui| {
                ui.colored_label(
                    AMBER,
                    format!("Ваша бронь · {} до {}", b.room, local(v, b.ends)),
                );
                if ui.button("Перейти к брони").clicked() {
                    self.tab = 3
                }
            });
        }
        if v.d.user.blocked > t {
            ui.colored_label(
                AMBER,
                format!("После отмены подождите {} с", v.d.user.blocked - t),
            );
        }
        let mut count = 0;
        for b in &v.d.buildings {
            if !self.campus.is_empty() && b != &self.campus {
                continue;
            }
            let rows: Vec<_> =
                v.d.rooms
                    .iter()
                    .filter(|r| {
                        &r.campus == b
                            && r.name.to_lowercase().contains(&self.filter.to_lowercase())
                            && (!self.free || available(r))
                    })
                    .collect();
            if rows.is_empty() {
                continue;
            }
            count += rows.len();
            ui.add_space(10.);
            ui.label(
                T::new(format!("Корпус {b}   /   {} этаж", rows[0].floor))
                    .strong()
                    .size(17.),
            );
            let cols = (ui.available_width() / 165.).floor().clamp(2., 5.) as usize;
            for row in rows.chunks(cols) {
                ui.columns(cols, |cells| {
                    for (cell, r) in cells.iter_mut().zip(row) {
                        let (label, color, sub) = if let Some(l) = lesson(&r.name) {
                            ("Занятие", RED, format!("До {}", stamp(l.end_min)))
                        } else if let Some(x) = current(&r.name) {
                            ("Бронь", AMBER, format!("До {}", local(v, x.ends)))
                        } else {
                            let (s, c) = status(r);
                            let next = v
                                .d
                                .lessons
                                .iter()
                                .filter(|l| l.room == r.name && l.weekday == day && l.start_min > m)
                                .map(|l| l.start_min)
                                .min();
                            (
                                if available(r) { "Свободно" } else { s },
                                c,
                                next.map_or_else(
                                    || format!("{} мест", r.capacity),
                                    |n| format!("Пара в {}", stamp(n)),
                                ),
                            )
                        };
                        card().inner_margin(12).show(cell, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(T::new(&r.name).size(20.).strong().color(INK));
                            ui.colored_label(color, label);
                            body(ui, sub);
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("Камера").clicked() {
                                    self.choose(v, r.name.clone())
                                }
                                if available(r)
                                    && mine.is_none()
                                    && v.d.user.blocked <= t
                                    && ui.small_button("Занять").clicked()
                                {
                                    self.ask = Some((
                                        format!(
                                            "Занять {} сейчас на {} мин?",
                                            r.name, self.minutes
                                        ),
                                        Job::Book(r.name.clone(), self.minutes),
                                    ))
                                }
                            });
                        });
                    }
                });
            }
        }
        if count == 0 {
            body(ui, "Кабинеты не найдены")
        }
    }
    fn reservations(&mut self, ui: &mut Ui, v: &View) {
        body(
            ui,
            "Одна бронь на пользователя. После собственной отмены действует пауза 5 минут.",
        );
        if v.bookings.is_empty() {
            ui.add_space(25.);
            ui.heading("Нет активных или будущих броней");
            return;
        }
        for b in &v.bookings {
            let mine = b.owner == v.d.user.id;
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.heading(format!("{}   №{}", b.room, b.id));
                    body(ui, format!("{} — {}", local(v, b.starts), local(v, b.ends)));
                    ui.label(if mine {
                        "Ваша бронь".into()
                    } else {
                        format!("ID {}", b.owner)
                    });
                    ui.colored_label(
                        GREEN,
                        if b.starts > v.d.clock {
                            "Ожидается"
                        } else if b.arrived > 0 {
                            "Есть люди"
                        } else if b.extended > 0 {
                            "Отсрочка"
                        } else if b.warned > 0 {
                            "Предупреждён"
                        } else {
                            "Действует"
                        },
                    );
                    if ui.button("Снять бронь").clicked() {
                        self.ask = Some((
                            format!(
                                "Снять №{} в {}? {}",
                                b.id,
                                b.room,
                                if mine {
                                    "Следующая бронь через 5 минут."
                                } else {
                                    "Пользователь получит уведомление."
                                }
                            ),
                            Job::Cancel(b.id),
                        ))
                    }
                });
            });
        }
    }
}

mod panels;
mod window;
pub use window::open;
