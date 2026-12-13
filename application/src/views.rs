fn status(r: &Room) -> (&'static str, C) {
    if r.stale {
        return ("Нет сигнала", DIM);
    }
    if let Some(reason) = &r.fault {
        return (
            if reason == "blocked" {
                "Проверьте объектив"
            } else {
                "Кадр завис"
            },
            C::LIGHT_RED,
        );
    }
    if r.camera == Some(1) {
        return ("Есть человек", C::LIGHT_RED);
    }
    if r.booking.is_some() {
        return ("Бронь", GOLD);
    }
    if !r.free {
        return ("Занятие", C::from_rgb(144, 178, 255));
    }
    ("Свободно", MINT)
}
fn level(r: &Room) -> String {
    let digits: String = r
        .name
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let floor = if digits.len() >= 3 {
        &digits[..digits.len() - 2]
    } else {
        "?"
    };
    format!("{} · этаж {}", r.campus, floor)
}
impl Desk {
    fn manage(&mut self, ui: &mut egui::Ui, live: bool) {
        ui.heading("Активные брони");
        ui.label(text(
            "Неявка · 12 минут непрерывно пустого кабинета. История сохраняется.",
        ));
        let active: Vec<_> = self
            .rooms
            .iter()
            .filter(|r| r.active_id.is_some())
            .collect();
        if active.is_empty() {
            ui.label(if live {
                "Нет активных броней"
            } else {
                "Нет связи с сервером"
            });
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for r in active {
                let id = r.active_id.unwrap();
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(16)
                    .corner_radius(10)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.strong(format!(
                                "№{id}   {}    {} – {}",
                                r.name,
                                r.started.as_deref().unwrap_or(""),
                                r.booking.as_deref().unwrap_or("")
                            ));
                            ui.label(if r.arrived == Some(true) {
                                "Присутствие зафиксировано"
                            } else if r.camera.is_none() {
                                "Автоочистка приостановлена"
                            } else {
                                "Ожидание прихода"
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add_enabled(live, egui::Button::new("Снять бронь"))
                                        .clicked()
                                    {
                                        self.release = Some((id, r.name.clone(), r.mine.is_none()))
                                    }
                                },
                            );
                        });
                    });
            }
        });
    }
    fn map(&mut self, ui: &mut egui::Ui, live: bool) {
        let levels: std::collections::BTreeSet<_> = self.rooms.iter().map(level).collect();
        if !levels.contains(&self.level) {
            self.level = levels.first().cloned().unwrap_or_default()
        }
        ui.horizontal_wrapped(|ui| {
            for l in levels {
                ui.selectable_value(&mut self.level, l.clone(), l);
            }
        });
        ui.label(text("Схема по номерам кабинетов · расположение условное. Выберите кабинет для просмотра и брони."));
        ui.horizontal_wrapped(|ui| {
            for (s, c) in [
                ("Свободно", MINT),
                ("Бронь", GOLD),
                ("Занятие или скоро пара", C::LIGHT_BLUE),
                ("Человек или сбой", C::LIGHT_RED),
                ("Нет связи", DIM),
            ] {
                ui.colored_label(c, s);
            }
        });
        ui.add_space(14.);
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut rooms: Vec<_> = self
                .rooms
                .iter()
                .filter(|r| level(r) == self.level)
                .collect();
            rooms.sort_by_key(|r| r.name.clone());
            for block in rooms.chunks(8) {
                for (i, row) in block.chunks(4).enumerate() {
                    if i == 1 {
                        ui.label(text(
                            "────────────────────   КОРИДОР   ────────────────────",
                        ));
                    }
                    let w = (ui.available_width() - 40.) / 4.;
                    ui.horizontal(|ui| {
                        for r in row {
                            let (s, c) = if live {
                                status(r)
                            } else {
                                ("Нет связи", DIM)
                            };
                            let btn = egui::Button::new(
                                T::new(format!("{}\n{s}", r.name)).size(17.).color(c),
                            )
                            .fill(c.gamma_multiply(0.13))
                            .stroke(egui::Stroke::new(1_f32, c))
                            .min_size(Vec2::new(w, 104.));
                            if ui
                                .add(btn)
                                .on_hover_text(r.next_lesson.as_deref().unwrap_or("Нет занятий"))
                                .clicked()
                            {
                                self.term = r.name.clone();
                                self.free = false;
                                self.tab = 0;
                            }
                        }
                    });
                }
                ui.add_space(16.);
            }
        });
    }
    fn chart(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Загрузка · 28 дней");
            let prev = self.scope.clone();
            egui::ComboBox::from_id_salt("room_stats")
                .selected_text(if prev.is_empty() {
                    "Все кабинеты"
                } else {
                    &prev
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.scope, String::new(), "Все кабинеты");
                    for r in &self.rooms {
                        ui.selectable_value(&mut self.scope, r.name.clone(), &r.name);
                    }
                });
            if prev != self.scope {
                self.stats.clear();
            }
            if ui.button("Обновить").clicked() || prev != self.scope {
                self.send(Task::Stats(self.scope.clone()))
            }
        });
        ui.label(text(
            "Алматы · доля минут с присутствием среди наблюдаемых. Серый — нет данных.",
        ));
        let (a, b) = self
            .stats
            .iter()
            .fold((0, 0), |(a, b), v| (a + v.2, b + v.3));
        if b == 0 {
            ui.label("Нет подтверждённых данных камеры за период.");
        } else {
            ui.colored_label(
                MINT,
                format!(
                    "Загрузка {:.1}%    ·    {a} из {b} мин наблюдения",
                    100. * a as f64 / b as f64
                ),
            );
        }
        let w = ((ui.available_width() - 55.) / 24.).clamp(27., 47.);
        let origin = ui.cursor().min + Vec2::new(38., 42.);
        for h in 0..24 {
            ui.painter().text(
                origin + Vec2::new((h as f32 + 0.5) * w, -18.),
                egui::Align2::CENTER_CENTER,
                format!("{h:02}"),
                egui::FontId::monospace(12.),
                DIM,
            );
        }
        for (i, day) in ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]
            .iter()
            .enumerate()
        {
            let start = origin + Vec2::new(0., i as f32 * 44.);
            ui.painter().text(
                start + Vec2::new(-25., 20.),
                egui::Align2::CENTER_CENTER,
                day,
                egui::FontId::proportional(14.),
                DIM,
            );
            for h in 0..24 {
                let rect = egui::Rect::from_min_size(
                    start + Vec2::new(h as f32 * w, 0.),
                    Vec2::new(w - 3., 40.),
                );
                let mut color = PANEL;
                let response = ui.interact(rect, egui::Id::new((i, h)), egui::Sense::hover());
                if let Some((_, _, n, total)) =
                    self.stats.iter().find(|v| v.0 == i as i32 + 1 && v.1 == h)
                {
                    let pct = 100 * n / total;
                    color = C::from_rgb(26, 75 + pct as u8, 115);
                    response.on_hover_text(format!("{day} {h}:00 · {n} из {total} мин · {pct}%"));
                    ui.painter().rect_filled(rect, 4., color);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        pct.to_string(),
                        egui::FontId::monospace(12.),
                        C::WHITE,
                    );
                } else {
                    ui.painter().rect_filled(rect, 4., color);
                }
            }
        }
    }
}
