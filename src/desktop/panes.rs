use super::{widgets::*, *};
use crate::render::{Display, View};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Key {
    width: usize,
    height: usize,
    mode: Mode,
    camera: Camera,
    generation: u64,
    grid: bool,
    fast: bool,
}

impl App {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0, PANEL);
        let x = r.left() + 12.;
        let y = r.center().y - 16.;
        let compact = r.width() < 900.;
        let mut dx = x;
        for (m, icon) in Mode::ALL.into_iter().zip([
            Icon::Cube,
            Icon::Texture,
            Icon::Wire,
            Icon::Heat,
            Icon::Regions,
        ]) {
            let active = m == self.mode;
            let name = if compact && !active {
                ""
            } else {
                tr_ui(m.label())
            };
            let width = if name.is_empty() {
                38.
            } else {
                p.layout_no_wrap(name.into(), FontId::proportional(14.), TEXT)
                    .size()
                    .x
                    + 44.
            };
            let kind = if m == Mode::Heat && self.trial().is_none() {
                Kind::Off
            } else if active {
                Kind::Selected
            } else {
                Kind::Ghost
            };
            if button(
                ui,
                rect(dx, y, width, 32.),
                ("mode", m as usize),
                Some(icon),
                name,
                kind,
            )
            .on_hover_text(tr_ui(m.label()))
            .clicked()
            {
                self.mode = m;
            }
            dx += width + 3.;
        }
        let right = r.right() - 12.;
        let cy = r.center().y;
        let camera = rect(right - 34., y, 34., 32.);
        if button(ui, camera, "orient", Some(Icon::Camera), "", Kind::Ghost)
            .on_hover_text(tr_ui("Vistas de cámara"))
            .clicked()
        {
            self.toggle_menu(Menu::View, camera);
        }
        if button(
            ui,
            rect(right - 70., y, 34., 32.),
            "reset",
            Some(Icon::Frame),
            "",
            Kind::Ghost,
        )
        .on_hover_text(tr_ui("Encuadrar  ·  F"))
        .clicked()
        {
            self.reset_camera();
        }
        if button(
            ui,
            rect(right - 106., y, 34., 32.),
            "grid",
            Some(Icon::Grid),
            "",
            if self.grid {
                Kind::Selected
            } else {
                Kind::Ghost
            },
        )
        .on_hover_text(tr_ui("Mostrar rejilla"))
        .clicked()
        {
            self.grid = !self.grid;
        }
        line(
            &p,
            pos2(right - 117., cy - 10.),
            pos2(right - 117., cy + 10.),
            LINE,
        );
        let width = if compact { 40. } else { 136. };
        let title = if compact {
            ""
        } else if self.linked {
            tr_ui("Sincronizadas")
        } else {
            tr_ui("Independientes")
        };
        if button(
            ui,
            rect(right - 128. - width, y, width, 32.),
            "link",
            Some(if self.linked {
                Icon::Link
            } else {
                Icon::Unlink
            }),
            title,
            if self.linked {
                Kind::Selected
            } else {
                Kind::Ghost
            },
        )
        .on_hover_text(tr_ui("Vincular las dos cámaras"))
        .clicked()
        {
            self.linked = !self.linked;
            if self.linked {
                self.camera[1] = self.camera[0];
            }
        }
        line(&p, r.left_bottom(), r.right_bottom(), LINE);
    }

    pub(super) fn panes(&mut self, ui: &mut Ui, r: Rect) {
        let w = ((r.width() - 1.) * 0.5).floor();
        let zones = [
            rect(r.left(), r.top(), w, r.height()),
            rect(r.right() - w, r.top(), w, r.height()),
        ];
        let painter = ui.painter().clone();
        painter.rect_filled(r, 0, LINE);
        let mut dragging = [false; 2];
        for (i, &area) in zones.iter().enumerate() {
            let response = ui.interact(area, ui.id().with(("orbit", i)), Sense::click_and_drag());
            let mut camera = self.camera[i];
            if response.double_clicked() {
                camera = Camera::default();
            }
            if response.dragged() {
                let d = ui.input(|x| x.pointer.delta());
                if response.dragged_by(PointerButton::Secondary)
                    || response.dragged_by(PointerButton::Middle)
                    || ui.input(|i| i.modifiers.shift)
                {
                    camera.pan += glam::Vec2::new(d.x, d.y) / w.min(area.height());
                } else {
                    camera.orbit(d.x, d.y);
                }
                dragging[i] = true;
            }
            if response.hovered() {
                let dy = ui.input(|i| i.smooth_scroll_delta.y);
                if dy.abs() > 0.01 {
                    camera.magnify(dy * 0.0025);
                    dragging[i] = true;
                }
            }
            if response.dragged() {
                response.on_hover_cursor(CursorIcon::Grabbing);
            } else {
                response.on_hover_cursor(CursorIcon::Grab);
            }
            if self.camera[i] != camera {
                self.camera[i] = camera;
                if self.linked {
                    self.camera[1 - i] = camera;
                }
                ui.ctx().request_repaint();
            }
        }
        if self.linked {
            dragging = [dragging[0] || dragging[1]; 2];
        }
        for (i, area) in zones.into_iter().enumerate() {
            self.pane(ui, area, i, dragging[i]);
        }
        if self.mode == Mode::Heat && self.trial().is_some() {
            let p = ui.painter();
            let bar = Rect::from_center_size(pos2(r.center().x, r.bottom() - 24.), vec2(306., 32.));
            p.rect_filled(bar, 6, Color32::from_black_alpha(194));
            label(
                p,
                bar.left_center() + vec2(13., 0.),
                Align2::LEFT_CENTER,
                "0",
                12.,
                TEXT,
            );
            let strip = rect(bar.left() + 32., bar.center().y - 4., 132., 8.);
            for k in 0..132 {
                let [r, g, b] = render::heat_color(k as f32 / 105.);
                p.rect_filled(
                    rect(strip.left() + k as f32, strip.top(), 1.1, 8.),
                    0,
                    Color32::from_rgb(r, g, b),
                );
            }
            line(
                p,
                pos2(strip.left() + 105., strip.top() - 3.),
                pos2(strip.left() + 105., strip.bottom() + 3.),
                TEXT,
            );
            let limit = self.trial().unwrap().report.parameters.tolerance_pct;
            label(
                p,
                bar.right_center() - vec2(12., 0.),
                Align2::RIGHT_CENTER,
                localized_format!("Límite  {}", "Limit  {}", pct(limit, 3)),
                12.,
                TEXT,
            );
        }
    }

    fn pane(&mut self, ui: &mut Ui, r: Rect, i: usize, fast: bool) {
        let p = ui.painter_at(r);
        p.rect_filled(r, 0, Color32::from_rgb(25, 31, 38));
        let Some(src) = self.src.clone() else {
            if i == 0 {
                label(
                    &p,
                    r.center(),
                    Align2::CENTER_CENTER,
                    tr_ui("Preparando el modelo…"),
                    16.,
                    DIM,
                );
            }
            return;
        };
        let trial = self.trial().cloned();
        if i == 1 && trial.is_none() {
            glyph(&p, Icon::Wire, r.center() - vec2(0., 38.), 42., MUTED);
            bold(
                &p,
                r.center() + vec2(0., 6.),
                Align2::CENTER_CENTER,
                tr_ui("Resultado"),
                17.,
                TEXT,
            );
            label(
                &p,
                r.center() + vec2(0., 34.),
                Align2::CENTER_CENTER,
                tr_ui("Ajusta los límites y pulsa Reconstruir"),
                14.,
                DIM,
            );
            return;
        }
        let mesh = if i == 0 {
            &src.mesh
        } else {
            &trial.as_ref().unwrap().mesh
        };
        let mode = self.mode;
        let mut factor = if fast {
            0.85
        } else {
            ui.ctx().pixels_per_point().max(1.) * 1.65
        };
        factor = factor.min(1860. / r.width().max(r.height()));
        let width = (r.width() * factor).round().max(8.) as usize;
        let height = (r.height() * factor).round().max(8.) as usize;
        let key = Key {
            width,
            height,
            mode,
            camera: self.camera[i],
            generation: self.generation,
            grid: self.grid,
            fast,
        };
        if self.cache[i].key != Some(key) {
            let view = View::fit(&src.mesh, self.camera[i], width, height);
            let heat = trial.as_ref().map(|t| {
                if i == 0 {
                    &t.evaluation.source_heat
                } else {
                    &t.evaluation.result_heat
                }
            });
            let display = Display {
                mode,
                heat,
                limit: trial
                    .as_ref()
                    .map_or(0., |t| t.report.parameters.limit(&src.mesh)),
                planes: if i == 0 {
                    Some(&src.analysis.planes)
                } else {
                    trial.as_ref().map(|t| t.evaluation.planes.as_slice())
                },
                grid: self.grid,
                result: i == 1,
                quality: !fast,
            };
            let pixels = render::render(mesh, view, &display);
            let img = ColorImage::from_rgba_unmultiplied([width, height], pixels.as_raw());
            let cache = &mut self.cache[i];
            if let Some(texture) = cache.texture.as_mut() {
                texture.set(img, TextureOptions::LINEAR);
            } else {
                cache.texture = Some(ui.ctx().load_texture(
                    format!("view{i}"),
                    img,
                    TextureOptions::LINEAR,
                ));
            }
            cache.key = Some(key);
        }
        if let Some(texture) = &self.cache[i].texture {
            p.image(texture.id(), r, rect(0., 0., 1., 1.), Color32::WHITE);
        }
        if self.camera[i].focus.is_some() {
            let pan = self.camera[i].pan * r.width().min(r.height());
            let xy = r.center() + vec2(pan.x, pan.y);
            p.circle_stroke(xy, 10., Stroke::new(3., Color32::from_black_alpha(180)));
            p.circle_stroke(xy, 10., Stroke::new(1.4, Color32::WHITE));
        }
        if fast {
            ui.ctx().request_repaint_after(Duration::from_millis(55));
        }
        let center = r.left_top() + vec2(22., 26.);
        let color = if i == 0 { SILVER } else { ACCENT };
        p.circle_filled(center, 4., color);
        let name = if i == 0 {
            "Original"
        } else {
            tr_ui("Resultado")
        };
        bold(
            &p,
            center + vec2(13., 0.),
            Align2::LEFT_CENTER,
            name,
            15.5,
            TEXT,
        );
        let method = trial.as_ref().and_then(|t| t.report.method);
        let subtitle = localized_format!("{} triángulos", "{} triangles", num(mesh.f.len()));
        label(
            &p,
            center + vec2(13., 22.),
            Align2::LEFT_CENTER,
            subtitle,
            13.,
            DIM,
        );
        if i == 1 {
            let reduction = 100. * (1. - mesh.f.len() as f64 / src.mesh.f.len() as f64);
            let badge = rect(r.right() - 99., r.top() + 14., 83., 26.);
            p.rect_filled(badge, 6, TEAL);
            bold(
                &p,
                badge.center(),
                Align2::CENTER_CENTER,
                format!(
                    "{}{}",
                    if reduction > 0. { "−" } else { "" },
                    pct(reduction.abs(), 1)
                ),
                12.,
                ACCENT,
            );
        }
        let info = if mode == Mode::Heat {
            if i == 0 {
                tr_ui("Distancia al resultado")
            } else {
                tr_ui("Distancia al original")
            }
        } else if mode == Mode::Regions {
            tr_ui("Planos por color")
        } else if i == 0 {
            tr_ui("Referencia")
        } else {
            method.map_or(tr_ui("Resultado"), |m| tr_ui(m.label()))
        };
        if mode == Mode::Heat {
            label(
                &p,
                center + vec2(13., 42.),
                Align2::LEFT_CENTER,
                info,
                12.,
                DIM,
            );
        } else {
            label(
                &p,
                r.right_bottom() - vec2(17., 21.),
                Align2::RIGHT_CENTER,
                info,
                12.,
                DIM,
            );
        }
        let axis = if mode == Mode::Heat && i == 1 {
            r.right_bottom() - vec2(49., 49.)
        } else {
            r.left_bottom() + vec2(49., -49.)
        };
        axes(&p, axis, self.camera[i]);
    }
}

fn axes(p: &Painter, center: Pos2, camera: Camera) {
    let [x, y, z] = camera.basis();
    let mut ids = [0, 1, 2];
    ids.sort_by(|&a, &b| z[a].total_cmp(&z[b]));
    for k in ids {
        let d = vec2(x[k], -y[k]);
        let end = center + 27. * d;
        let color = [
            Color32::from_rgb(247, 124, 111),
            Color32::from_rgb(126, 219, 153),
            Color32::from_rgb(112, 164, 255),
        ][k];
        p.line_segment([center, end], Stroke::new(1.7, color));
        p.circle_filled(end, 2., color);
        bold(
            p,
            end + d.normalized() * 10.,
            Align2::CENTER_CENTER,
            ["X", "Y", "Z"][k],
            10.,
            color,
        );
    }
    p.circle_filled(center, 2.4, TEXT);
}
