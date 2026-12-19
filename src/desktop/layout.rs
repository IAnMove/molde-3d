use super::{widgets::*, *};

impl App {
    pub(super) fn layout(&mut self, ctx: &Context) {
        CentralPanel::default()
            .frame(Frame::NONE.fill(CANVAS))
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                let header = if bounds.height() < 760. { 55. } else { 65. };
                let side = (bounds.width() * 0.227).clamp(280., 348.);
                let footer = 31.;
                let metrics = if bounds.height() < 760. { 167. } else { 200. };
                let work = bounds.width() - side;
                let controls = rect(work, header, side, bounds.height() - header - footer);
                let graph = rect(0., header + 52., work, controls.height() - 52. - metrics);
                self.header(ui, rect(0., 0., bounds.width(), header));
                self.toolbar(ui, rect(0., header, work, 52.));
                self.panes(ui, graph);
                self.summary(ui, rect(0., graph.bottom(), work, metrics));
                ui.add_enabled_ui(self.job.is_none(), |ui| self.controls(ui, controls));
                self.footer(
                    ui,
                    rect(0., bounds.bottom() - footer, bounds.width(), footer),
                );
                if let Some(job) = &self.job {
                    let p = ui.painter();
                    let card = Rect::from_center_size(graph.center(), vec2(318., 56.));
                    p.rect_filled(card, 9, PANEL);
                    border(p, card, 9, LINE);
                    ui.place(
                        rect(card.left() + 18., card.top() + 16., 24., 24.),
                        Spinner::new().color(ACCENT),
                    );
                    label(
                        ui.painter(),
                        card.left_center() + vec2(53., 0.),
                        Align2::LEFT_CENTER,
                        format!(
                            "{}  ·  {:.1} s",
                            job.title,
                            job.started.elapsed().as_secs_f32()
                        ),
                        14.,
                        TEXT,
                    );
                }
            });
        if let Some((kind, anchor)) = self.menu {
            self.menu(ctx, kind, anchor);
        }
        if self.details {
            self.details(ctx);
        }
        if self.show_config {
            self.config(ctx);
        }
        if let Some(message) = self.failure.clone() {
            let mut closed = false;
            let modal = Modal::new(Id::new("problem")).show(ctx, |ui| {
                ui.set_width(435.);
                ui.colored_label(GOLD, tr_ui("No se pudo completar la operación"));
                ui.label(message);
                ui.add_space(8.);
                if ui.button(tr_ui("Entendido")).clicked() {
                    closed = true;
                }
            });
            if closed || modal.should_close() {
                self.failure = None;
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0, PANEL);
        let y = r.center().y;
        logo(&p, pos2(21., y - 15.), 30.);
        bold(
            &p,
            pos2(62., y - 1.),
            Align2::LEFT_CENTER,
            "Molde",
            23.,
            TEXT,
        );
        line(&p, pos2(158., y - 14.), pos2(158., y + 14.), LINE);
        let busy = self.job.is_some();
        let name = self.src.as_ref().map_or_else(
            || tr_ui("Modelo 3D").into(),
            |s| {
                if s.info.sample.is_some() {
                    tr_ui(&s.info.name).to_owned()
                } else {
                    s.info.name.clone()
                }
            },
        );
        let ex = rect(r.right() - 449., y - 17., 127., 34.);
        let language = rect(ex.left() - 76., y - 16., 66., 32.);
        if button(
            ui,
            language,
            "language",
            None,
            if english() { "ES" } else { "EN" },
            Kind::Secondary,
        )
        .on_hover_text(if english() { "Español" } else { "English" })
        .clicked()
        {
            language::toggle();
            ui.ctx().request_repaint();
        }
        glyph(&p, Icon::Cube, pos2(189., y), 18., DIM);
        let name = ellipsis(&p, &name, (language.left() - 245.).max(40.), 15.);
        label(&p, pos2(208., y), Align2::LEFT_CENTER, &name, 15., TEXT);
        let tw = p
            .layout_no_wrap(name, FontId::proportional(15.), TEXT)
            .size()
            .x;
        if let Some(src) = &self.src {
            let tag = if src.info.sample.is_some() {
                tr_ui("EJEMPLO")
            } else {
                "LOCAL"
            };
            let chip = rect(
                220. + tw,
                y - 10.,
                if tag == "LOCAL" { 53. } else { 68. },
                20.,
            );
            if chip.right() + 12. < language.left() {
                p.rect_filled(chip, 4, FIELD);
                bold(&p, chip.center(), Align2::CENTER_CENTER, tag, 10., DIM);
            }
        }
        if button(
            ui,
            ex,
            "examples",
            Some(Icon::Layers),
            tr_ui("Ejemplos"),
            if busy { Kind::Off } else { Kind::Ghost },
        )
        .clicked()
        {
            self.toggle_menu(Menu::Examples, ex);
        }
        let open = rect(r.right() - 309., y - 18., 128., 36.);
        if button(
            ui,
            open,
            "open",
            Some(Icon::Open),
            tr_ui("Importar"),
            if busy { Kind::Off } else { Kind::Secondary },
        )
        .on_hover_text(tr_ui("OBJ, STL, PLY, GLB o GLTF  ·  Ctrl+O"))
        .clicked()
        {
            self.open(ui.ctx());
        }
        let export = rect(r.right() - 168., y - 18., 146., 36.);
        let enabled = !busy && self.trial().is_some();
        if button(
            ui,
            export,
            "export",
            Some(Icon::Export),
            tr_ui("Exportar  "),
            if enabled { Kind::Primary } else { Kind::Off },
        )
        .clicked()
        {
            self.toggle_menu(Menu::Export, export);
        }
        glyph(
            &p,
            Icon::Chevron,
            export.right_center() - vec2(15., 0.),
            12.,
            if enabled { DARK } else { MUTED },
        );
        line(&p, r.left_bottom(), r.right_bottom(), LINE);
    }

    fn summary(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0, PANEL);
        line(&p, r.left_top(), r.right_top(), LINE);
        let x = r.left() + 22.;
        let small = r.height() < 190.;
        let cy = r.top() + if small { 21. } else { 26. };
        glyph(&p, Icon::Chart, pos2(x + 9., cy), 19., ACCENT);
        bold(
            &p,
            pos2(x + 29., cy),
            Align2::LEFT_CENTER,
            tr_ui("Comparativa"),
            15.5,
            TEXT,
        );
        if self.trials.len() > 1 && r.width() > 810. {
            let same = self.trials[0].mesh.f.len() == self.trials[1].mesh.f.len();
            let text = if same {
                tr_ui("Mismo número de triángulos")
            } else {
                tr_ui("Recuentos efectivos distintos")
            };
            label(
                &p,
                pos2(x + 163., cy),
                Align2::LEFT_CENTER,
                text,
                12.5,
                if same { DIM } else { GOLD },
            );
        }
        if button(
            ui,
            rect(r.right() - 148., cy - 15., 128., 30.),
            "info",
            Some(Icon::Info),
            tr_ui("Ver informe"),
            if self.src.is_some() {
                Kind::Secondary
            } else {
                Kind::Off
            },
        )
        .clicked()
        {
            self.details = true;
        }
        let title_y = cy + if small { 29. } else { 38. };
        let row_h = if small { 32. } else { 37. };
        let start = title_y + 14.;
        let width = r.width() - 40.;
        let left = r.left() + 20.;
        let compact = width < 850.;
        let columns = if compact {
            [0.00, 0.348, 0.49, 0.62, 0.74, 0.87, 0.98, 0.]
        } else {
            [0., 0.315, 0.424, 0.534, 0.651, 0.762, 0.878, 0.983]
        };
        let headings = if compact {
            [
                tr_ui("Modelo"),
                "Tris",
                tr_ui("Vértices"),
                tr_ui("H. aprox."),
                "Chamfer",
                tr_ui("Silueta"),
                tr_ui("Normales"),
                "",
            ]
        } else {
            [
                tr_ui("Modelo"),
                tr_ui("Triángulos"),
                tr_ui("Vértices"),
                "Hausdorff",
                "Chamfer",
                tr_ui("Silueta"),
                tr_ui("Normales"),
                "GLB",
            ]
        };
        let hints = [
            tr_ui("Selecciona una fila de resultado para verla y exportarla"),
            tr_ui("Caras efectivas"),
            tr_ui("Vértices geométricos soldados"),
            tr_ui("Máximo observado en ambos sentidos, como porcentaje de la diagonal"),
            tr_ui("Media simétrica de distancias, como porcentaje de la diagonal"),
            tr_ui("Pérdida media de IoU en vistas ortográficas"),
            tr_ui("Error angular medio de las normales geométricas"),
            tr_ui("Tamaño de la malla codificada con los mismos ajustes GLB"),
        ];
        for i in 0..if compact { 7 } else { 8 } {
            let c = if i == 0 {
                left + 13.
            } else {
                left + columns[i] * width
            };
            let align = if i == 0 {
                Align2::LEFT_CENTER
            } else {
                Align2::RIGHT_CENTER
            };
            label(&p, pos2(c, title_y), align, headings[i], 12.5, MUTED);
            let area = rect(if i == 0 { c } else { c - 72. }, title_y - 11., 72., 22.);
            ui.interact(area, ui.id().with(("head", i)), Sense::hover())
                .on_hover_text(hints[i]);
        }
        let Some(src) = self.src.clone() else {
            return;
        };
        let mut selection = None;
        let total = self.trials.len() + 1;
        for i in 0..total {
            let row = rect(left, start + row_h * i as f32, width, row_h);
            let is_result = i > 0;
            let active = is_result && self.selected == i - 1;
            let trial = if is_result {
                Some(&self.trials[i - 1])
            } else {
                None
            };
            let mut bg = if active {
                Color32::from_rgb(25, 52, 51)
            } else {
                Color32::TRANSPARENT
            };
            if is_result {
                let response = ui
                    .interact(row, ui.id().with(("result", i)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if response.hovered() && !active {
                    bg = FIELD;
                }
                if response.clicked() {
                    selection = Some(i - 1);
                }
                if let Some(t) = trial {
                    let notes = &t.report.steps.notes;
                    response.on_hover_text(format!(
                        "{}\n{}{}",
                        language::route_text(&t.report.steps.route),
                        if t.report.passes() {
                            tr_ui("Dentro del presupuesto y del margen geométrico observado")
                        } else {
                            tr_ui("Revisar el informe de calidad")
                        },
                        if notes.is_empty() {
                            String::new()
                        } else {
                            format!("\n{}", notes.join("\n"))
                        }
                    ));
                }
            }
            if active || bg != Color32::TRANSPARENT {
                p.rect_filled(row.shrink2(vec2(0., 1.)), 6, bg);
            } else {
                line(&p, row.left_top(), row.right_top(), LINE);
            }
            let y = row.center().y;
            let color = if active {
                ACCENT
            } else if is_result {
                TEXT
            } else {
                SILVER
            };
            let (title, values) = if let Some(t) = trial {
                let r = &t.report;
                let s = &r.scores;
                (
                    tr_ui(r.method.unwrap().label()),
                    [
                        num(r.result.triangles),
                        num(r.result.vertices),
                        pct(s.hausdorff_pct, 3),
                        pct(s.chamfer_pct, 3),
                        pct(s.silhouette_loss_pct, 2),
                        format!("{}°", dec(s.normal_deg, 2)),
                        bytes(r.result_glb_bytes as u64),
                    ],
                )
            } else {
                (
                    "Original",
                    [
                        num(src.info.topology.triangles),
                        num(src.info.topology.vertices),
                        "—".into(),
                        "—".into(),
                        "—".into(),
                        "—".into(),
                        bytes(src.info.input_file_bytes.unwrap_or(src.info.glb_bytes)),
                    ],
                )
            };
            let marker = pos2(left + 16., y);
            if let Some(t) = trial {
                p.circle_stroke(
                    marker,
                    5.7,
                    Stroke::new(1.3, if active { ACCENT } else { MUTED }),
                );
                if active {
                    p.circle_filled(marker, 3.2, ACCENT);
                }
                let state = if t.report.passes() && t.report.result.clean() {
                    (Icon::Check, ACCENT)
                } else {
                    (Icon::Warning, GOLD)
                };
                glyph(
                    &p,
                    state.0,
                    pos2(
                        left + width * columns[1] - if compact { 58. } else { 86. },
                        y,
                    ),
                    15.,
                    state.1,
                );
            } else {
                p.circle_filled(marker, 4., SILVER);
            }
            let title = ellipsis(
                &p,
                title,
                width * columns[1] - if compact { 97. } else { 130. },
                13.5,
            );
            label(
                &p,
                pos2(left + 32., y),
                Align2::LEFT_CENTER,
                title,
                13.5,
                color,
            );
            for (k, v) in values.iter().take(if compact { 6 } else { 7 }).enumerate() {
                let over = trial.is_some_and(|t| {
                    (k == 2 && !t.report.scores.observed_within_tolerance)
                        || (k == 0 && !t.report.within_budget)
                });
                label(
                    &p,
                    pos2(left + width * columns[k + 1], y),
                    Align2::RIGHT_CENTER,
                    v,
                    if compact { 12. } else { 13.5 },
                    if over {
                        GOLD
                    } else if is_result {
                        TEXT
                    } else {
                        DIM
                    },
                );
            }
        }
        if let Some(next) = selection {
            self.select(next);
        }
        if total == 1 {
            label(
                &p,
                pos2(left + 13., start + row_h + 20.),
                Align2::LEFT_CENTER,
                tr_ui("La comparación aparecerá aquí al reconstruir."),
                13.,
                MUTED,
            );
        }
    }

    fn footer(&self, ui: &mut Ui, r: Rect) {
        let p = ui.painter();
        line(p, r.left_top(), r.right_top(), LINE);
        let c = r.left_center() + vec2(21., 0.);
        let (msg, col) = if !self.notice.is_empty() {
            (ellipsis(p, &self.notice, r.width() * 0.5, 12.), ACCENT)
        } else if let Some(job) = &self.job {
            (job.title.clone(), DIM)
        } else if let Some(t) = self.trial() {
            let r = &t.report;
            let text = if let Some(search) = &r.search {
                if search.accepted {
                    tr_ui("Menor malla conforme entre las ensayadas")
                } else {
                    tr_ui("Ninguna reducción ensayada cumplió los objetivos")
                }
            } else if !r.source.topology.clean() {
                tr_ui("El original tiene defectos geométricos")
            } else if !r.within_budget {
                tr_ui("Se supera el presupuesto")
            } else if !r.scores.topology_compatible {
                tr_ui("Revisar cambios topológicos")
            } else if !r.scores.observed_within_tolerance {
                tr_ui("Error superior al límite")
            } else if !r.result.clean() {
                tr_ui("La malla conserva defectos")
            } else if r.scores.envelope.verdict == crate::metrics::Verdict::Unresolved {
                tr_ui("Muestreo conforme. Cota continua sin resolver")
            } else if r.scores.envelope.verdict == crate::metrics::Verdict::Within {
                tr_ui("Cota geométrica verificada")
            } else {
                tr_ui("Margen geométrico observado")
            };
            (
                text.into(),
                if r.passes() && r.result.clean() {
                    ACCENT
                } else {
                    GOLD
                },
            )
        } else {
            (tr_ui("Modelo listo para reconstruir").into(), DIM)
        };
        p.circle_filled(c, 3.5, col);
        label(p, c + vec2(12., 0.), Align2::LEFT_CENTER, msg, 12.5, col);
        let help = if r.width() > 1220. {
            tr_ui(
                "Arrastrar  ·  Orbitar       Mayús + arrastrar  ·  Desplazar       Rueda  ·  Zoom       F  ·  Encuadrar",
            )
        } else {
            tr_ui("Arrastrar  ·  Orbitar      Rueda  ·  Zoom      F  ·  Encuadrar")
        };
        label(
            p,
            r.right_center() - vec2(22., 0.),
            Align2::RIGHT_CENTER,
            help,
            12.5,
            DIM,
        );
    }

    fn menu(&mut self, ctx: &Context, kind: Menu, anchor: Rect) {
        let items: Vec<_> = match kind {
            Menu::Examples => Sample::ALL
                .iter()
                .map(|&s| (tr_ui(s.label()), ""))
                .collect(),
            Menu::Profiles => vec![
                (
                    tr_ui("Cerca · hasta 24.000"),
                    tr_ui("0,2 % de la diagonal. Atlas de 2048 px si hay texturas."),
                ),
                (
                    tr_ui("Equilibrado · hasta 12.000"),
                    tr_ui("0,3 % de la diagonal. Atlas de 2048 px si hay texturas."),
                ),
                (
                    tr_ui("Móvil · hasta 6.000"),
                    tr_ui("0,6 % de la diagonal. Atlas de 1024 px si hay texturas."),
                ),
                (
                    tr_ui("Lejos · hasta 3.000"),
                    tr_ui("1,0 % de la diagonal. Atlas de 512 px si hay texturas."),
                ),
            ],
            Menu::Method => Method::ALL
                .iter()
                .map(|&m| (tr_ui(m.label()), tr_ui(m.description())))
                .collect(),
            Menu::Export => vec![
                (
                    tr_ui("GLB con materiales"),
                    tr_ui("Archivo único para motores y Blender"),
                ),
                ("OBJ + MTL", tr_ui("Con mapas de imagen separados")),
                (
                    tr_ui("GLB con atlas nuevo"),
                    tr_ui("Color, normales y metal/rugosidad a 2048 px"),
                ),
                (
                    tr_ui("Informe JSON"),
                    tr_ui("Medidas y parámetros de la comparación"),
                ),
                (
                    tr_ui("Cuatro niveles GLB"),
                    tr_ui(
                        "Genera los cuatro perfiles con el método elegido. Si activas el atlas, cada perfil emplea su resolución. Incluye informes CSV y JSON.",
                    ),
                ),
            ],
            Menu::View => vec![
                (tr_ui("Isométrica"), ""),
                (tr_ui("Frontal"), ""),
                (tr_ui("Superior"), ""),
                (tr_ui("Lateral"), ""),
                (
                    tr_ui("Mayor error"),
                    tr_ui(
                        "Centra el peor punto medido y muestra el mapa de error. Una pieza interior puede quedar oculta.",
                    ),
                ),
            ],
        };
        let w = if kind == Menu::View { 188. } else { 265. };
        // El selector de métodos es el menú más alto. En portátiles de
        // poca altura todas las opciones también deben ser accesibles.
        let screen = ctx.content_rect();
        let row_height = if kind == Menu::Method {
            ((screen.bottom() - anchor.bottom() - 24.) / items.len() as f32).clamp(26., 35.)
        } else {
            35.
        };
        let bottom_limit = screen.bottom() - row_height * items.len() as f32 - 17.;
        let pos = pos2(
            (anchor.right() - w).max(10.),
            (anchor.bottom() + 5.)
                .min(bottom_limit)
                .max(screen.top() + 5.),
        );
        let mut choice = None;
        let area = Area::new(Id::new("options"))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                Frame::popup(ui.style())
                    .inner_margin(5.)
                    .fill(PANEL)
                    .show(ui, |ui| {
                        ui.set_width(w - 12.);
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        for (i, (name, tip)) in items.iter().enumerate() {
                            let (r, resp) =
                                ui.allocate_exact_size(vec2(w - 12., row_height), Sense::click());
                            let selected = kind == Menu::Method && Method::ALL[i] == self.method
                                || kind == Menu::Examples
                                    && self
                                        .src
                                        .as_ref()
                                        .is_some_and(|s| s.info.sample == Some(Sample::ALL[i]));
                            let p = ui.painter();
                            if resp.hovered() {
                                p.rect_filled(r, 5, FIELD);
                            }
                            label(
                                p,
                                r.left_center() + vec2(11., 0.),
                                Align2::LEFT_CENTER,
                                *name,
                                14.,
                                if selected { ACCENT } else { TEXT },
                            );
                            if selected {
                                glyph(
                                    p,
                                    Icon::Check,
                                    r.right_center() - vec2(17., 0.),
                                    15.,
                                    ACCENT,
                                );
                            }
                            if resp.clicked() {
                                choice = Some(i);
                            }
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                            if !tip.is_empty() {
                                resp.on_hover_text(*tip);
                            }
                        }
                    });
            });
        if let Some(i) = choice {
            self.menu = None;
            match kind {
                Menu::Examples => self.load(ctx, Asset::Demo(Sample::ALL[i])),
                Menu::Profiles => {
                    if let Some(src) = &self.src {
                        let level = crate::lod::Level::ALL[i].preset(src);
                        self.params = level.params;
                        self.atlas = level.atlas;
                        if self.atlas.is_some() {
                            self.mode = Mode::Textured;
                        }
                    }
                }
                Menu::Method => self.method = Method::ALL[i],
                Menu::Export if i == 4 => self.save_levels(ctx),
                Menu::Export => self.save(ctx, ["glb", "obj", "glb", "json"][i], i == 2),
                Menu::View if i == 4 => {
                    if let Some(hit) = self.trial().and_then(|t| t.report.scores.envelope.location)
                    {
                        self.camera = [Camera::at_witness(hit); 2];
                        self.mode = Mode::Heat;
                    }
                }
                Menu::View => {
                    let mut cam = Camera::default();
                    match i {
                        1 => {
                            cam.yaw = 0.;
                            cam.pitch = 0.;
                        }
                        2 => {
                            cam.yaw = 0.;
                            cam.pitch = std::f32::consts::FRAC_PI_2;
                        }
                        3 => {
                            cam.yaw = std::f32::consts::FRAC_PI_2;
                            cam.pitch = 0.;
                        }
                        _ => {}
                    }
                    self.camera = [cam; 2];
                }
            }
        } else if ctx.input(|i| {
            i.key_pressed(Key::Escape)
                || i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p))
        }) {
            self.menu = None;
        }
    }
}
