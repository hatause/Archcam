use super::*;
impl Desk {
    pub(super) fn cameras(&mut self, ui: &mut Ui, v: &View) {
        ui.horizontal_wrapped(|ui| {
            for r in &v.d.rooms {
                if ui
                    .selectable_label(self.room == r.name, T::new(&r.name).color(status(r).1))
                    .clicked()
                {
                    self.choose(v, r.name.clone())
                }
            }
        });
        ui.add_space(14.);
        let Some(r) = v.d.rooms.iter().find(|r| r.name == self.room) else {
            return;
        };
        let (s, c) = status(r);
        ui.columns(2, |cols| {
            card().show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.heading(&r.name);
                    ui.colored_label(c, s);
                });
                let side = ui.available_width().min(438.);
                if r.source == "simulator" {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(side, side * 0.65), egui::Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect, 10., SIDE);
                    for i in 0..20 {
                        let center = rect.min
                            + Vec2::new(
                                side * ((i % 5) as f32 + 0.5) / 5.,
                                side * 0.65 * ((i / 5) as f32 + 0.5) / 4.,
                            );
                        p.rect_filled(
                            egui::Rect::from_center_size(
                                center,
                                Vec2::new(side * 0.14, side * 0.082),
                            ),
                            4.,
                            if i < r.people {
                                MINT
                            } else {
                                C::from_rgb(50, 82, 80)
                            },
                        );
                    }
                    body(ui, "Симуляция · условная схема присутствия");
                } else if let Some((t, tex)) = &self.texture
                    && t.elapsed().as_secs() < 3
                {
                    ui.image((tex.id(), Vec2::splat(side)));
                    body(ui, "Локальный кадр · без записи на диск");
                } else {
                    ui.allocate_ui(Vec2::new(side, 200.), |ui| {
                        ui.centered_and_justified(|ui| ui.label("Ожидание видеопотока"));
                    });
                }
                body(
                    ui,
                    format!(
                        "Людей  {}     FPS  {:.1}     Уверенность  {:.0}%",
                        if r.people < 0 {
                            "—".into()
                        } else {
                            r.people.to_string()
                        },
                        r.fps,
                        r.confidence * 100.
                    ),
                );
                body(ui, format!("Источник  {}   /   {}", r.source, r.detector));
            });
            card().show(&mut cols[1], |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Источник камеры");
                body(
                    ui,
                    "Из .env для настроенного потока RTSP или локального устройства",
                );
                ui.horizontal_wrapped(|ui| {
                    for (title, value) in [
                        ("Из .env", ""),
                        ("Симулятор", "simulator"),
                        ("Веб-камера", "webcam:0"),
                        ("Видео", "file:"),
                    ] {
                        if ui
                            .selectable_label(
                                if value == "file:" || value == "webcam:0" {
                                    self.input.starts_with(value.trim_end_matches('0'))
                                } else {
                                    self.input == value
                                },
                                title,
                            )
                            .clicked()
                        {
                            self.input = value.into()
                        }
                    }
                });
                if self.input.starts_with("file:") {
                    body(ui, "Перетащите видео сюда или введите путь после file:")
                }
                if !self.input.is_empty() && self.input != "simulator" {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input).desired_width(f32::INFINITY),
                    );
                }
                ui.add(
                    egui::Slider::new(&mut self.threshold, 0.1..=0.95)
                        .text("Порог YOLO")
                        .fixed_decimals(2),
                );
                if primary(ui, "Применить и перезапустить") {
                    self.texture = None;
                    self.send(Job::Device(
                        r.name.clone(),
                        self.input.clone(),
                        self.threshold,
                    ))
                }
                if r.source == "simulator" {
                    ui.separator();
                    ui.heading("Проверка сценария");
                    for (title, n) in [
                        ("Пустой кабинет", 0),
                        ("Вошли люди", 3),
                        ("Отключить сигнал", -1),
                        ("Вернуть сценарий", -2),
                    ] {
                        if ui.button(title).clicked() {
                            self.send(Job::Sim(r.name.clone(), n))
                        }
                    }
                    body(
                        ui,
                        format!(
                            "Вход {} с · выход {} с · потеря сигнала {} с",
                            num("OCCUPIED_SEC", 2),
                            num("EMPTY_SEC", 120),
                            num("OFFLINE_SEC", 10)
                        ),
                    );
                }
            });
        });
    }
    pub(super) fn schedule(&mut self, ui: &mut Ui, v: &View) {
        body(
            ui,
            "Перетащите XLSX или XLS в окно или укажите путь. Импорт заменит всю неделю.",
        );
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.file).desired_width(320.));
            if ui.button("Проверить").clicked() {
                self.send(Job::Excel(self.file.clone(), "preview".into()))
            }
            for (title, mode) in [("Импорт", "strict"), ("Только верные", "partial")]
            {
                if ui
                    .add_enabled(!self.dirty, egui::Button::new(title))
                    .clicked()
                {
                    self.ask = Some((
                        if mode == "partial" {
                            "Заменить неделю только корректными строками?"
                        } else {
                            "Заменить всю неделю из Excel?"
                        }
                        .into(),
                        Job::Excel(self.file.clone(), mode.into()),
                    ))
                }
            }
        });
        if !self.report.is_empty() {
            egui::ScrollArea::vertical()
                .id_salt("errors")
                .max_height(100.)
                .show(ui, |ui| {
                    body(ui, &self.report);
                });
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Версия {} · {} занятий",
                self.ver,
                self.table.len()
            ));
            if ui.button("Загрузить").clicked() {
                if self.dirty {
                    self.ask = Some(("Отменить несохранённые изменения?".into(), Job::Read))
                } else {
                    self.send(Job::Read)
                }
            }
            if ui.button("+ Занятие").clicked() {
                self.table.insert(
                    0,
                    Lesson {
                        room: v.d.rooms[0].name.clone(),
                        weekday: 1,
                        start_min: 540,
                        end_min: 620,
                        subject: "Занятие".into(),
                        teacher: String::new(),
                        cohort: String::new(),
                    },
                );
                self.dirty = true;
            }
            if ui
                .add_enabled(self.dirty, egui::Button::new("Сохранить неделю"))
                .clicked()
            {
                self.ask = Some((
                    "Применить все изменения расписания?".into(),
                    Job::Save(self.ver, self.table.clone()),
                ))
            }
            if ui
                .add_enabled(!self.dirty && self.ver > 0, egui::Button::new("Откат"))
                .clicked()
            {
                self.ask = Some((
                    "Восстановить прошлую версию расписания?".into(),
                    Job::Rollback,
                ))
            }
        });
        if self.dirty {
            ui.colored_label(AMBER, "Есть несохранённые изменения");
        }
        let mut del = None;
        egui::ScrollArea::horizontal().show(ui, |ui| {
            egui::Grid::new("timetable")
                .spacing([8., 8.])
                .striped(true)
                .show(ui, |ui| {
                    for s in [
                        "Кабинет",
                        "День",
                        "Начало",
                        "Конец",
                        "Предмет",
                        "Преподаватель",
                        "Группа",
                        "",
                    ] {
                        ui.strong(s);
                    }
                    ui.end_row();
                    for (i, l) in self.table.iter_mut().enumerate() {
                        self.dirty |= ui
                            .add(egui::TextEdit::singleline(&mut l.room).desired_width(67.))
                            .changed();
                        self.dirty |= ui
                            .add(egui::DragValue::new(&mut l.weekday).range(1..=7))
                            .changed();
                        for n in [&mut l.start_min, &mut l.end_min] {
                            self.dirty |= ui
                                .add(
                                    egui::DragValue::new(n)
                                        .range(0..=1440)
                                        .custom_formatter(|v, _| stamp(v as i64))
                                        .custom_parser(|s| {
                                            let (h, m) = s.split_once(':')?;
                                            let mm = m.parse::<u32>().ok()?;
                                            if mm >= 60 {
                                                return None;
                                            }
                                            Some(h.parse::<f64>().ok()? * 60. + mm as f64)
                                        }),
                                )
                                .changed();
                        }
                        for (value, w) in [
                            (&mut l.subject, 160.),
                            (&mut l.teacher, 144.),
                            (&mut l.cohort, 85.),
                        ] {
                            self.dirty |= ui
                                .add(egui::TextEdit::singleline(value).desired_width(w))
                                .changed();
                        }
                        if ui.small_button("Удалить").clicked() {
                            del = Some(i)
                        }
                        ui.end_row();
                    }
                });
        });
        if let Some(i) = del {
            self.table.remove(i);
            self.dirty = true;
        }
    }
    pub(super) fn stats(&mut self, ui: &mut Ui, v: &View) {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("scope")
                .selected_text(if self.scope.is_empty() {
                    "Все кабинеты"
                } else {
                    &self.scope
                })
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(&mut self.scope, String::new(), "Все кабинеты")
                        .clicked()
                    {
                        self.send(Job::Stats(String::new()))
                    }
                    for r in &v.d.rooms {
                        if ui
                            .selectable_value(&mut self.scope, r.name.clone(), &r.name)
                            .clicked()
                        {
                            self.send(Job::Stats(r.name.clone()))
                        }
                    }
                });
            if ui.button("Обновить").clicked() {
                self.send(Job::Stats(self.scope.clone()))
            }
            body(ui, "Последние 28 дней · по местному времени");
        });
        let tz = v.d.timezone.parse::<chrono_tz::Tz>().unwrap();
        let mut cells = [[(0i64, 0i64); 24]; 7];
        let (mut busy, mut total) = (0, 0);
        for (h, b, t) in &self.heat {
            let dt = chrono::DateTime::from_timestamp(*h * 3600, 0)
                .unwrap()
                .with_timezone(&tz);
            let cell = &mut cells[dt.weekday().num_days_from_monday() as usize][dt.hour() as usize];
            cell.0 += b;
            cell.1 += t;
            busy += b;
            total += t;
        }
        ui.add_space(16.);
        ui.heading(if total == 0 {
            "Пока нет наблюдений".into()
        } else {
            format!(
                "Занято {:.1}% времени  ·  {busy} из {total} мин наблюдений",
                busy as f64 * 100. / total as f64
            )
        });
        body(
            ui,
            "Числа показывают долю минут с присутствием. Серый цвет означает отсутствие данных.",
        );
        ui.add_space(12.);
        let w = ((ui.available_width() - 60.) / 24.).max(27.);
        egui::ScrollArea::horizontal().show(ui, |ui| {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(44. + 24. * w, 330.), egui::Sense::hover());
            for h in 0..24 {
                ui.painter().text(
                    rect.min + Vec2::new(44. + w * (h as f32 + 0.5), 15.),
                    egui::Align2::CENTER_CENTER,
                    h,
                    egui::FontId::monospace(13.),
                    GREY,
                );
            }
            for (row, day) in ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]
                .iter()
                .enumerate()
            {
                let y = rect.min.y + 50. + row as f32 * 42.;
                ui.painter().text(
                    egui::pos2(rect.min.x + 12., y),
                    egui::Align2::CENTER_CENTER,
                    day,
                    egui::FontId::proportional(14.),
                    INK,
                );
                for (h, (b, t)) in cells[row].iter().copied().enumerate() {
                    let center = egui::pos2(rect.min.x + 44. + w * (h as f32 + 0.5), y);
                    let r = egui::Rect::from_center_size(center, Vec2::new(w - 3., 38.));
                    let pct = (100 * b).checked_div(t).unwrap_or(0);
                    let color = if t == 0 {
                        C::from_rgb(219, 226, 224)
                    } else {
                        C::from_rgb(19, 155 - pct as u8, 114 - pct as u8 / 2)
                    };
                    ui.painter().rect_filled(r, 4., color);
                    if t > 0 {
                        ui.painter().text(
                            center,
                            egui::Align2::CENTER_CENTER,
                            pct,
                            egui::FontId::monospace(13.),
                            C::WHITE,
                        );
                    }
                    ui.interact(r, ui.id().with((row, h)), egui::Sense::hover())
                        .on_hover_text(format!("{day} {h}:00 · {b} из {t} мин"));
                }
            }
        });
    }
}
