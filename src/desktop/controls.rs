use super::{widgets::*, *};
use crate::{analysis::Topology, metrics::Verdict};

#[derive(Clone, Copy)]
enum Scale {
    Triangles,
    Error,
    Weight,
}
fn control(
    ui: &mut Ui,
    r: Rect,
    title: &str,
    val: &mut f64,
    range: [f64; 2],
    scale: Scale,
    enabled: bool,
) {
    let (decimals, suffix, log) = match scale {
        Scale::Triangles => (0, "", true),
        Scale::Error => (3, " %", true),
        Scale::Weight => (0, " %", false),
    };
    let p = ui.painter().clone();
    let [low, high] = range;
    let before = *val;
    let y = r.top() + 13.;
    label(
        &p,
        pos2(r.left(), y),
        Align2::LEFT_CENTER,
        title,
        14.,
        if enabled { TEXT } else { MUTED },
    );
    let box_rect = rect(r.right() - 89., r.top(), 89., 26.);
    p.rect_filled(box_rect, 5, FIELD);
    border(&p, box_rect, 5, LINE);
    let speed = if decimals > 0 {
        0.005
    } else if high <= 100. {
        0.5
    } else {
        (before * 0.004).max(1.)
    };
    let dv = DragValue::new(val)
        .range(low..=high)
        .speed(speed)
        .fixed_decimals(decimals)
        .suffix(suffix)
        .custom_formatter(move |x, _| dec(x, decimals))
        .custom_parser(|s| s.trim().replace(',', ".").parse().ok());
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(title)
            .max_rect(box_rect)
            .layout(Layout::centered_and_justified(Direction::LeftToRight)),
    );
    child
        .add_enabled(enabled, dv)
        .on_hover_text(tr_ui("Arrastra o haz clic para escribir"));
    let bar = rect(r.left() + 1., r.bottom() - 13., r.width() - 2., 4.);
    let resp = ui.interact(
        bar.expand2(vec2(5., 9.)),
        ui.id().with(("slider", title)),
        if enabled {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    if let Some(mouse) = resp.interact_pointer_pos() {
        let t = ((mouse.x - bar.left()) / bar.width()).clamp(0., 1.) as f64;
        *val = if log {
            low * (high / low).powf(t)
        } else {
            low + (high - low) * t
        };
        let factor = 10f64.powi(decimals as i32);
        *val = (*val * factor).round() / factor;
    }
    let fraction = if (high - low).abs() < 1e-10 {
        1.
    } else if log {
        (*val / low).ln() / (high / low).ln()
    } else {
        (*val - low) / (high - low)
    };
    let x = bar.left() + bar.width() * fraction.clamp(0., 1.) as f32;
    p.rect_filled(bar, 3, Color32::from_rgb(55, 64, 76));
    let color = if enabled { ACCENT } else { MUTED };
    p.rect_filled(Rect::from_min_max(bar.min, pos2(x, bar.bottom())), 3, color);
    p.circle_filled(
        pos2(x, bar.center().y),
        if resp.hovered() || resp.dragged() {
            7.
        } else {
            5.8
        },
        color,
    );
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand);
    } else {
        resp.on_hover_text(tr_ui("Este método no aplica este peso."));
    }
}

fn toggle(ui: &mut Ui, r: Rect, text: &str, on: &mut bool, enabled: bool) {
    let p = ui.painter().clone();
    let kind = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(r, ui.id().with(text), kind);
    if resp.clicked() && enabled {
        *on = !*on;
    }
    let bg = if *on && enabled { ACCENT } else { LINE };
    let knob = if *on && enabled { DARK } else { DIM };
    let pill = Rect::from_center_size(r.right_center() - vec2(17., 0.), vec2(34., 19.));
    p.rect_filled(pill, 10, bg);
    p.circle_filled(
        pill.center() + vec2(if *on && enabled { 7.5 } else { -7.5 }, 0.),
        6.6,
        knob,
    );
    label(
        &p,
        r.left_center(),
        Align2::LEFT_CENTER,
        text,
        13.7,
        if enabled { TEXT } else { MUTED },
    );
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand);
    }
}

impl App {
    pub(super) fn controls(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0, PANEL);
        line(&p, r.left_top(), r.left_bottom(), LINE);
        let x = r.left() + 23.;
        let w = r.width() - 46.;
        let small = r.height() < 735.;
        let gap = if small { 8. } else { 16. };
        let ch = if small { 45. } else { 52. };
        let mut y = r.top() + 25.;
        glyph(&p, Icon::Sliders, pos2(x + 9., y), 19., ACCENT);
        bold(
            &p,
            pos2(x + 29., y),
            Align2::LEFT_CENTER,
            tr_ui("Reconstrucción"),
            16.,
            TEXT,
        );
        let more = rect(x + w - 30., y - 15., 30., 30.);
        if button(ui, more, "advanced", Some(Icon::More), "", Kind::Ghost)
            .on_hover_text(tr_ui("Ajustes de medición"))
            .clicked()
        {
            self.show_config = true;
        }
        y += if small { 24. } else { 38. };
        label(
            &p,
            pos2(x, y),
            Align2::LEFT_CENTER,
            tr_ui("Método"),
            13.,
            DIM,
        );
        let preset_button = rect(x + w - 139., y - 12., 139., 24.);
        let name = self
            .src
            .as_ref()
            .and_then(|src| {
                crate::lod::Level::ALL
                    .into_iter()
                    .map(|l| l.preset(src))
                    .find(|level| level.params == self.params && level.atlas == self.atlas)
            })
            .map_or(tr_ui("Perfiles de calidad"), |preset| tr_ui(preset.label));
        let response = ui.interact(preset_button, ui.id().with("profiles"), Sense::click());
        label(
            &p,
            pos2(preset_button.right() - 18., y),
            Align2::RIGHT_CENTER,
            name,
            12.5,
            ACCENT,
        );
        glyph(
            &p,
            Icon::Chevron,
            pos2(preset_button.right() - 6., y),
            13.,
            ACCENT,
        );
        if response.clicked() {
            self.toggle_menu(Menu::Profiles, preset_button);
        }
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tr_ui(
                "Elegir presupuesto, tolerancia y atlas por distancia de cámara",
            ));
        y += 15.;
        let select = rect(x, y, w, 37.);
        let resp = ui.interact(select, ui.id().with("choose_method"), Sense::click());
        p.rect_filled(select, 6, if resp.hovered() { HOVER } else { FIELD });
        border(&p, select, 6, LINE);
        glyph(
            &p,
            Icon::Wire,
            select.left_center() + vec2(20., 0.),
            17.,
            ACCENT,
        );
        label(
            &p,
            select.left_center() + vec2(37., 0.),
            Align2::LEFT_CENTER,
            tr_ui(self.method.label()),
            14.5,
            TEXT,
        );
        glyph(
            &p,
            Icon::Chevron,
            select.right_center() - vec2(18., 0.),
            15.,
            DIM,
        );
        if resp.clicked() {
            self.toggle_menu(Menu::Method, select);
        }
        resp.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tr_ui(self.method.description()));
        y = select.bottom() + gap + 5.;
        let mut budget = self.params.budget as f64;
        let size = self.src.as_ref().map_or(50000, |s| s.mesh.f.len());
        let high = size.max(self.params.budget).max(12) as f64;
        control(
            ui,
            rect(x, y, w, ch),
            tr_ui("Triángulos máx."),
            &mut budget,
            [1., high],
            Scale::Triangles,
            true,
        );
        self.params.budget = budget as usize;
        y += ch + gap;
        control(
            ui,
            rect(x, y, w, ch),
            tr_ui("Error máximo"),
            &mut self.params.tolerance_pct,
            [0.001, 10.],
            Scale::Error,
            true,
        );
        y += ch + 6.;
        let abs = self.src.as_ref().map_or(0., |s| self.params.limit(&s.mesh));
        label(
            &p,
            pos2(x, y),
            Align2::LEFT_CENTER,
            localized_format!(
                "{} u · {} px a 256 px/diagonal",
                "{} u · {} px at 256 px/diagonal",
                dec(abs, 5),
                dec(self.params.tolerance_pct * 2.56, 2)
            ),
            12.5,
            DIM,
        );
        ui.interact(rect(x, y - 7., w, 14.), ui.id().with("scale_note"), Sense::hover())
            .on_hover_text(tr_ui("Objetivo de distancia espacial a escala ortográfica de 256 píxeles por diagonal 3D. La silueta y el sombreado se miden por separado."));
        y += gap + 7.;
        line(&p, pos2(x, y), pos2(x + w, y), LINE);
        y += gap;
        let mut edges = self.params.edges * 100.;
        let weighted = !matches!(self.method, Method::Qem | Method::Update | Method::Planar);
        control(
            ui,
            rect(x, y, w, ch),
            tr_ui("Preservar bordes"),
            &mut edges,
            [0., 100.],
            Scale::Weight,
            weighted,
        );
        self.params.edges = edges / 100.;
        y += ch + gap * 0.75;
        let mut detail = self.params.detail * 100.;
        control(
            ui,
            rect(x, y, w, ch),
            tr_ui("Detalles pequeños"),
            &mut detail,
            [0., 100.],
            Scale::Weight,
            weighted,
        );
        self.params.detail = detail / 100.;
        y += ch + gap * 0.42;
        let reference = if self.against == Method::Qem {
            tr_ui("Comparar con QEM").to_string()
        } else {
            localized_format!("Comparar · {}", "Compare · {}", tr_ui(self.against.label()))
        };
        toggle(
            ui,
            rect(x, y, w, 32.),
            &reference,
            &mut self.match_qem,
            self.method != self.against,
        );
        y += 32.;
        toggle(
            ui,
            rect(x, y, w, 30.),
            tr_ui("Buscar menos caras"),
            &mut self.optimize,
            true,
        );
        y += 30. + gap * 0.7;
        let busy = self.job.is_some();
        let launch = rect(x, y, w, 41.);
        if button(
            ui,
            launch,
            "build",
            Some(Icon::Play),
            if busy {
                tr_ui("Procesando…")
            } else if self.optimize {
                tr_ui("Buscar y reconstruir")
            } else {
                tr_ui("Reconstruir")
            },
            if busy || self.src.is_none() {
                Kind::Off
            } else {
                Kind::Primary
            },
        )
        .on_hover_text(tr_ui("Reconstruir con estos parámetros  ·  Intro"))
        .clicked()
        {
            self.process(ui.ctx());
        }
        y = launch.bottom() + 12.;
        if let Some(t) = self.trials.first() {
            let mut used = t.report.parameters;
            if let Some(trace) = &t.report.search {
                used.budget = trace.ceiling;
            }
            let requested = t
                .report
                .search
                .as_ref()
                .map(|x| x.requested)
                .or(t.report.method);
            let changed = used != self.params
                || requested != Some(self.method)
                || t.report.search.as_ref().map(|s| s.goal) != self.optimize.then_some(self.goal)
                || t.report.protocol != self.protocol
                || self.atlas != t.report.atlas_size
                || (self.method != self.against && self.match_qem).then_some(self.against)
                    != self.trials.get(1).and_then(|b| b.report.method);
            if changed {
                label(
                    &p,
                    pos2(x + w / 2., y + 4.),
                    Align2::CENTER_CENTER,
                    tr_ui("Hay cambios sin aplicar"),
                    12.5,
                    GOLD,
                );
            } else if !busy {
                let info = if let Some(trace) = &t.report.search {
                    localized_format!(
                        "{} pruebas  ·  {} s de búsqueda",
                        "{} trials  ·  {} s search",
                        trace.probes.len(),
                        dec(trace.elapsed_ms / 1000., 2)
                    )
                } else {
                    t.report.atlas_size.map_or_else(
                        || {
                            localized_format!(
                                "{} ms de proceso",
                                "{} ms processing",
                                dec(t.report.reconstruction_ms, 1)
                            )
                        },
                        |n| {
                            format!(
                                "Atlas {n} px  ·  {} ms",
                                dec(t.report.reconstruction_ms + t.report.bake_ms, 0)
                            )
                        },
                    )
                };
                label(
                    &p,
                    pos2(x + w / 2., y + 4.),
                    Align2::CENTER_CENTER,
                    info,
                    12.5,
                    MUTED,
                );
            }
        }
        y += 22.;
        if let Some(src) = &self.src {
            let available = r.bottom() - y;
            if available >= 72. {
                y += if available > 170. { 12. } else { 0. };
                line(&p, pos2(x, y), pos2(x + w, y), LINE);
                bold(
                    &p,
                    pos2(x, y + 24.),
                    Align2::LEFT_CENTER,
                    tr_ui("Análisis del original"),
                    13.5,
                    TEXT,
                );
                let f = &src.info.features;
                let t = &src.info.topology;
                let rows = [
                    (
                        tr_ui("Regiones planas"),
                        format!(
                            "{}  ·  {}",
                            num(f.planar_regions),
                            pct(f.planar_area_pct, 1)
                        ),
                    ),
                    (tr_ui("Aristas marcadas"), num(f.sharp_edges)),
                    (
                        tr_ui("Cilindros / esferas"),
                        format!("{} / {}", f.cylinders, f.spheres),
                    ),
                    (
                        tr_ui("Conos / redondeos"),
                        format!(
                            "{} / {}",
                            f.conical_regions,
                            f.cylindrical_fillets + f.spherical_corners
                        ),
                    ),
                    (tr_ui("Componentes"), num(t.components)),
                    (tr_ui("Contornos abiertos"), num(t.boundary_loops)),
                    (tr_ui("Intersecciones"), num(t.intersections)),
                ];
                y += 53.;
                for (title, value) in rows {
                    if y > r.bottom() - 14. {
                        break;
                    }
                    label(&p, pos2(x, y), Align2::LEFT_CENTER, title, 13., DIM);
                    label(&p, pos2(x + w, y), Align2::RIGHT_CENTER, value, 13., TEXT);
                    y += 23.;
                }
            }
        }
    }

    pub(super) fn config(&mut self, ctx: &Context) {
        let mut close = false;
        let modal=Modal::new(Id::new("config")).show(ctx,|ui|{
            ui.set_width(410.);
            ui.heading(tr_ui("Comparación y calidad"));
            ScrollArea::vertical().max_height(ctx.content_rect().height()-162.).show(ui,|ui|{
            ui.add_space(6.);
            ui.label(tr_ui("Método de referencia"));
            ComboBox::from_id_salt("against").selected_text(tr_ui(self.against.label())).width(230.).show_ui(ui,|ui|{
                for m in Method::ALL {ui.selectable_value(&mut self.against,m,tr_ui(m.label()));}
            });
            ui.label(tr_ui("UV y mapas de los resultados"));
            let atlas_label=|size:Option<u32>|size.map_or(tr_ui("Conservar o reproyectar").to_string(),|x|localized_format!("Hornear atlas de {x} px", "Bake {x} px atlas"));
            ComboBox::from_id_salt("atlas").selected_text(atlas_label(self.atlas)).width(230.).show_ui(ui,|ui|{
                for size in [None,Some(512),Some(1024),Some(2048),Some(4096)]{
                    ui.selectable_value(&mut self.atlas,size,atlas_label(size));
                }
            });
            ui.label(RichText::new(tr_ui("El atlas calcula color, normales y metal/rugosidad antes de medir. Se aplica a los dos métodos.")).size(13.).color(DIM));
            ui.separator();
            ui.checkbox(&mut self.optimize,tr_ui("Buscar menos caras"));
            if self.optimize{
                ui.horizontal(|ui|{
                    ui.label(tr_ui("Rondas"));
                    ui.add(DragValue::new(&mut self.goal.rounds).range(2..=20));
                });
                ui.horizontal(|ui|{
                    ui.label(tr_ui("Pérdida máxima de silueta media"));
                    ui.add(DragValue::new(&mut self.goal.max_silhouette).range(0.0..=100.0).speed(0.02).suffix(" %"));
                });
                ui.horizontal(|ui|{
                    ui.label(tr_ui("Error máximo de normales geométricas medias"));
                    ui.add(DragValue::new(&mut self.goal.max_normal).range(0.0..=180.0).speed(0.1).suffix("°"));
                });
                ui.checkbox(&mut self.goal.alternate,tr_ui("Contrastar ajustes de QEM controlado"));
                ui.label(RichText::new(tr_ui("Elige el menor recuento conforme entre los ensayados. Si solicitas la cota continua debe verificarse. Las texturas se hornean y evalúan al final.")).size(13.).color(DIM));
            }
            ui.separator();
            ui.add_space(6.);
            ui.label(tr_ui("Muestras por área y sentido"));
            ui.add(DragValue::new(&mut self.protocol.samples).speed(250.).range(32..=1_000_000));
            ui.label(tr_ui("Semilla del muestreo"));
            ui.add(DragValue::new(&mut self.protocol.seed));
            ui.label(tr_ui("Resolución de las nueve siluetas"));
            ui.add(DragValue::new(&mut self.protocol.resolution).range(32..=2048).suffix(" px"));
            ui.label(tr_ui("Celdas para acotar la distancia continua"));
            ui.add(DragValue::new(&mut self.protocol.bound_cells).speed(1000.).range(0..=20_000_000));
            ui.label(RichText::new(tr_ui("Con cero se usa el máximo observado. Con un valor mayor, se subdividen zonas dudosas en ambos sentidos. Puede quedar sin resolver.")).size(13.).color(DIM));
            });
            ui.add_space(8.);
            ui.horizontal(|ui|{
                if ui.button(tr_ui("Valores iniciales")).clicked(){self.protocol=Protocol::default();self.against=Method::Qem;self.atlas=None;self.optimize=false;self.goal=Default::default();}
                if ui.button(tr_ui("Aplicar al reconstruir")).clicked(){close=true;}
            });
        });
        if close || modal.should_close() {
            self.show_config = false;
        }
    }

    pub(super) fn details(&mut self, ctx: &Context) {
        let Some(src) = self.src.clone() else {
            return;
        };
        let trial = self.trial().cloned();
        let mut close = false;
        let modal=Modal::new(Id::new("report")).show(ctx,|ui|{
            ui.set_width(670.);
            ui.horizontal(|ui|{
                ui.heading(tr_ui("Informe de geometría"));
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                    if ui.button(tr_ui("Cerrar")).clicked(){close=true;}
                });
            });
            ui.separator();
            ScrollArea::vertical().max_height(ctx.content_rect().height()-162.).show(ui,|ui|{
                ui.set_width(646.);
                if let Some(t)=&trial{
                    let r=&t.report;let s=&r.scores;let topo=&src.info.topology;
                    ui.label(RichText::new(language::route_text(&r.steps.route)).color(ACCENT).size(16.));
                    if let Some(trace)=&r.search{
                        let text=if trace.accepted{tr_ui("Menor malla conforme entre las ensayadas")}else{tr_ui("No se encontró una reducción conforme")};
                        ui.label(RichText::new(text).color(if trace.accepted{ACCENT}else{GOLD}));
                        ui.label(localized_format!("{} pruebas en {} s. Silueta ≤ {} y normales ≤ {}°", "{} trials in {} s. Silhouette ≤ {} and normals ≤ {}°",trace.probes.len(),dec(trace.elapsed_ms/1000.,2),pct(trace.goal.max_silhouette,2),dec(trace.goal.max_normal,2)));
                        ui.collapsing(tr_ui("Ver presupuestos ensayados"),|ui|{
                            Grid::new("search").striped(true).spacing([13.,4.]).show(ui,|ui|{
                                for t in [tr_ui("Método"),tr_ui("Techo"),tr_ui("Caras"),tr_ui("Máximo"),tr_ui("Silueta"),tr_ui("Normales"),tr_ui("Cumple")]{ui.label(t);}
                                ui.end_row();
                                for probe in &trace.probes{
                                    ui.label(probe.method.id());ui.label(num(probe.budget));ui.label(num(probe.triangles));
                                    ui.label(pct(probe.hausdorff_pct,3));ui.label(pct(probe.silhouette_loss_pct,3));
                                    ui.label(format!("{}°",dec(probe.normal_deg,2)));
                                    ui.label(if probe.accepted{tr_ui("Sí")}else{"No"});ui.end_row();
                                }
                            });
                        });
                    }
                    let state=match s.envelope.verdict{
                        Verdict::Within=>tr_ui("Dentro de la envolvente según la cota numérica"),
                        Verdict::Unresolved=>tr_ui("Cota sin resolver. El máximo observado no certifica el límite."),
                        Verdict::Exceeded=>tr_ui("Hay muestras fuera del límite"),
                        Verdict::Sampled=>tr_ui("Máximo observado por muestreo, sin cota continua"),
                    };
                    ui.label(RichText::new(state).color(if s.observed_within_tolerance{DIM}else{GOLD}));
                    ui.add_space(5.);
                    topology_table(ui,topo,Some(&r.result));
                    ui.separator();
                    Grid::new("quality").num_columns(2).spacing([42.,6.]).show(ui,|ui|{
                        let mut row=|name:&str,value:String|{ui.label(RichText::new(name).color(DIM));ui.label(value);ui.end_row();};
                        row(tr_ui("Hausdorff aprox."),format!("{} u  ·  {}",dec(s.hausdorff,7),pct(s.hausdorff_pct,5)));
                        row(tr_ui("Muestras de ida / vuelta"),format!("{} / {} u",dec(s.original_to_result,7),dec(s.result_to_original,7)));
                        row(tr_ui("Chamfer simétrica"),format!("{} u  ·  {}",dec(s.chamfer,7),pct(s.chamfer_pct,5)));
                        row(tr_ui("Normales media / p95"),format!("{}° / {}°",dec(s.normal_deg,3),dec(s.normal_p95_deg,3)));
                        row(tr_ui("Normales de sombreado"),format!("{}°",dec(s.shading_normal_deg,3)));
                        if let Some(color)=s.albedo_mae_pct{row(tr_ui("Diferencia de color base (MAE)"),pct(color,3));}
                        row(tr_ui("Pérdida de silueta (1 − IoU)"),localized_format!("{}  ·  {} vistas", "{}  ·  {} views",pct(s.silhouette_loss_pct,4),s.silhouette_per_view_pct.len()));
                        row(tr_ui("Cambio de volumen"),s.volume_change_pct.map_or(tr_ui("No aplicable").into(),|x|pct(x,4)));
                        row(tr_ui("Vértices GLB del original / resultado"),format!("{} / {}",num(r.source.render_vertices),num(r.render_vertices)));
                        let (a,b)=(r.source.draw,r.draw);
                        row(tr_ui("Primitivas GLB"),format!("{} / {}",num(a.primitives),num(b.primitives)));
                        row(tr_ui("Atributos e índices"),format!("{} / {}",bytes((a.vertex_bytes+a.index_bytes) as u64),bytes((b.vertex_bytes+b.index_bytes) as u64)));
                        row(tr_ui("Texturas RGBA8 sin mipmaps"),format!("{} / {} MiB",dec(a.rgba8_bytes as f64/1048576.,2),dec(b.rgba8_bytes as f64/1048576.,2)));
                        row(tr_ui("Salida · transformaciones FIFO 16"),localized_format!("{} → {} estimadas", "{} → {} estimated",num(b.fifo16_before),num(b.fifo16_after)));
                        if let Some(raw)=r.source.input_file_bytes{row(tr_ui("Archivo recibido"),bytes(raw));}
                        row(tr_ui("GLB normalizado / resultado"),format!("{} / {}",bytes(r.source.glb_bytes),bytes(r.result_glb_bytes as u64)));
                        row(tr_ui("Análisis / proceso / medida"),format!("{} / {} / {} ms",dec(r.source.analysis_ms,1),dec(r.reconstruction_ms,1),dec(r.evaluation_ms,1)));
                        if let Some(size)=r.atlas_size{row(tr_ui("Horneado de mapas"),format!("{size} px  ·  {} ms",dec(r.bake_ms,1)));}
                        row(tr_ui("Muestras / semilla"),format!("{} / {}",num(r.protocol.samples),r.protocol.seed));
                        row(tr_ui("Celdas de verificación"),num(s.envelope.cells));
                        row(tr_ui("Parches rehechos / intactos"),format!("{} / {}",num(r.steps.replaced),num(r.steps.retained)));
                        row(tr_ui("Inserciones / proyecciones"),format!("{} / {}",num(r.steps.inserted),num(r.steps.projected)));
                    });
                    for note in &r.steps.notes{ui.colored_label(GOLD,note);}
                    if !s.topology_compatible{ui.colored_label(GOLD,tr_ui("La topología cambió o aparecieron defectos."));}
                }else{topology_table(ui,&src.info.topology,None);}
                if !src.info.topology.clean(){ui.colored_label(GOLD,tr_ui("El original ya tenía defectos. Se omite la comparación de volumen."));}
                for note in &src.info.warnings{ui.colored_label(GOLD,note);}
                if let Some(bytes_in)=src.info.input_file_bytes{
                    ui.label(localized_format!("Archivo de entrada    {}", "Input file    {}",bytes(bytes_in)));
                }
                ui.label(RichText::new(tr_ui("Las distancias relativas usan la diagonal de la caja original. Los túneles se estiman con el género de la superficie orientable.")).size(13.).color(DIM));
                ui.add_space(8.);
            });
            if trial.is_some() && ui.button(tr_ui("Guardar informe JSON")).clicked(){self.save(ctx,"json",false);}
        });
        if close || modal.should_close() {
            self.details = false;
        }
    }
}

fn topology_table(ui: &mut Ui, orig: &Topology, dst: Option<&Topology>) {
    let values = |t: &Topology| {
        [
            num(t.triangles),
            num(t.vertices),
            num(t.components),
            num(t.boundary_edges),
            num(t.boundary_loops),
            t.genus.map_or("—".into(), num),
            num(t.nonmanifold_edges),
            num(t.nonmanifold_vertices),
            num(t.flipped_edges),
            num(t.intersections),
            num(t.degenerate_removed),
            t.volume.map_or("—".into(), |x| dec(x, 6)),
        ]
    };
    let a = values(orig);
    let b = dst.map(values);
    Grid::new("topology")
        .spacing([52., 5.])
        .striped(true)
        .show(ui, |ui| {
            ui.strong(tr_ui("Topología"));
            ui.strong("Original");
            ui.strong(tr_ui("Resultado"));
            ui.end_row();
            for (i, key) in [
                tr_ui("Triángulos"),
                tr_ui("Vértices geométricos"),
                tr_ui("Componentes"),
                tr_ui("Aristas de borde"),
                tr_ui("Contornos abiertos"),
                tr_ui("Túneles (género)"),
                tr_ui("Aristas no manifold"),
                tr_ui("Vértices no manifold"),
                tr_ui("Aristas mal orientadas"),
                tr_ui("Pares en intersección"),
                tr_ui("Degeneradas descartadas"),
                tr_ui("Volumen (u³)"),
            ]
            .iter()
            .enumerate()
            {
                ui.colored_label(DIM, *key);
                ui.label(&a[i]);
                ui.label(b.as_ref().map_or("—", |b| b[i].as_str()));
                ui.end_row();
            }
        });
}
