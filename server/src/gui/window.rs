use super::*;
impl Drop for Desk {
    fn drop(&mut self) {
        self.stop()
    }
}
impl eframe::App for Desk {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(175));
        self.events(ctx);
        let online = self.data.is_some();
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
        {
            if matches!(
                path.extension()
                    .and_then(|x| x.to_str())
                    .unwrap_or("")
                    .to_lowercase()
                    .as_str(),
                "xlsx" | "xls"
            ) {
                self.file = path.display().to_string();
                if online {
                    self.navigate(2);
                    self.send(Job::Excel(self.file.clone(), "preview".into()))
                }
            } else if self.tab == 1 {
                self.input = format!("file:{}", path.display())
            }
        }
        egui::SidePanel::left("menu")
            .exact_width(208.)
            .resizable(false)
            .frame(egui::Frame::new().inner_margin(18).fill(SIDE))
            .show(ctx, |ui| {
                ui.add_space(8.);
                ui.label(T::new("Айтутор").color(MINT).size(28.).strong());
                ui.label(
                    T::new("Панель администратора")
                        .color(C::LIGHT_GRAY)
                        .size(13.),
                );
                ui.add_space(32.);
                for (i, title) in NAV.iter().enumerate() {
                    let active = i == self.tab;
                    let button = egui::Button::new(T::new(*title).size(16.).color(if active {
                        INK
                    } else {
                        C::WHITE
                    }))
                    .corner_radius(8.)
                    .fill(if active { MINT } else { SIDE })
                    .stroke(egui::Stroke::NONE)
                    .min_size(Vec2::new(170., 40.));
                    if ui.add_enabled(online || i == 5, button).clicked() {
                        self.navigate(i)
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    if ui.button("Открыть сайт").clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab(env(
                            "CAMPUS_URL",
                            "http://127.0.0.1:8090",
                        )))
                    }
                    ui.add_space(8.);
                    ui.label(
                        T::new(format!(
                            "Telegram · {}",
                            if self.robot.running() {
                                self.robot.status.as_str()
                            } else {
                                "Выключен"
                            }
                        ))
                        .size(13.)
                        .color(if self.robot.ready {
                            MINT
                        } else {
                            C::LIGHT_GRAY
                        }),
                    );
                    ui.label(
                        T::new(if online {
                            "Rust API · Работает"
                        } else {
                            "Rust API · Нет связи"
                        })
                        .color(if online { MINT } else { C::LIGHT_GRAY })
                        .size(13.),
                    );
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(22))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(T::new(NAV[self.tab]).size(28.).color(INK).strong());
                    if let Some(v) = &self.data {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            body(ui, local(v, v.d.clock));
                            if v.d.rooms.iter().any(|r| r.source == "simulator") {
                                ui.colored_label(AMBER, "Есть симуляторы");
                            }
                        });
                    }
                });
                body(ui, &self.message);
                ui.add_space(9.);
                egui::ScrollArea::vertical()
                    .id_salt(self.tab)
                    .show(ui, |ui| {
                        if self.tab == 5 {
                            self.services(ui)
                        } else if let Some(v) = self.data.take() {
                            match self.tab {
                                0 => self.overview(ui, &v),
                                1 => self.cameras(ui, &v),
                                2 => self.schedule(ui, &v),
                                3 => self.reservations(ui, &v),
                                4 => self.stats(ui, &v),
                                _ => {}
                            }
                            self.data = Some(v);
                        }
                    });
            });
        if let Some((title, job)) = &self.ask {
            let mut decision = 0;
            egui::Modal::new("confirm".into()).show(ctx, |ui| {
                ui.set_max_width(430.);
                ui.heading(title);
                ui.horizontal(|ui| {
                    if ui.button("Назад").clicked() {
                        decision = 1
                    }
                    if primary(ui, "Подтвердить") {
                        decision = 2
                    }
                });
            });
            if decision == 2 {
                if matches!(job, Job::Stop) {
                    self.stop()
                } else {
                    self.send(job.clone())
                }
            }
            if decision != 0 {
                self.ask = None
            }
        }
    }
}
pub fn open() -> eframe::Result {
    if let Ok(path) = std::env::current_exe()
        && let Some(root) = path.parent()
        && root.join("config/sim_scenarios.yaml").exists()
    {
        std::env::set_current_dir(root).ok();
    }
    dotenvy::dotenv().ok();
    sqlx::any::install_default_drivers();
    eframe::run_native(
        "Айтутор · Управление кампусом",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1260., 840.])
                .with_min_inner_size([940., 610.]),
            ..Default::default()
        },
        Box::new(|cc| {
            let mut style = (*cc.egui_ctx.style()).clone();
            style.visuals = egui::Visuals::light();
            style.visuals.override_text_color = Some(INK);
            style.visuals.selection.bg_fill = MINT;
            style.visuals.widgets.inactive.weak_bg_fill = C::from_rgb(220, 234, 228);
            style.spacing.button_padding = Vec2::new(10., 7.);
            style.spacing.item_spacing = Vec2::new(9., 7.);
            for id in [egui::TextStyle::Body, egui::TextStyle::Button] {
                style
                    .text_styles
                    .insert(id, egui::FontId::proportional(15.));
            }
            cc.egui_ctx.set_style(style);
            let mut desk = Desk::default();
            desk.minutes = 80;
            desk.file = "samples/schedule_sample.xlsx".into();
            desk.start();
            Ok(Box::new(desk))
        }),
    )
}
