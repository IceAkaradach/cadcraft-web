//! Touch: tapping an object while a command asks for a point (DIST, LINE, DIMLINEAR…) offers
//! its key points — start, midpoint, end, centre, or the nearest point on it — so the user says
//! which one they mean instead of relying on which object snaps happen to be on.

use cadcraft_doc::Prim;
use cadcraft_engine::Input;
use cadcraft_geom::{Segment, Vec2};
use egui::{Color32, Pos2, Rect, RichText, Stroke, pos2, vec2};

use crate::CadApp;
use crate::canvas::Xf;

/// How far from the pen an object still counts as tapped, in screen points (a fingertip).
const TAP_REACH: f64 = 14.0;

/// The open menu of points for one tapped object.
#[derive(Clone, Debug, PartialEq)]
pub struct PointChoice {
    /// Where the tap was, on screen: the menu opens beside it.
    pub screen: Pos2,
    /// The choices, labelled, in drawing coordinates.
    pub options: Vec<(&'static str, Vec2)>,
}

/// The key points of the object under `raw` (a tap in drawing coordinates): for a line or the
/// tapped segment of a polyline its start, midpoint and end; for an arc those and its centre;
/// for a circle or ellipse its centre. The nearest point on the object comes last. `None` when
/// nothing is under the tap or it has no points to offer.
pub fn choices_at(app: &CadApp, raw: Vec2, xf: &Xf) -> Option<Vec<(&'static str, Vec2)>> {
    if !(xf.scale.is_finite() && xf.scale > 0.0) {
        return None;
    }
    let st = app.session.state().ok()?;
    let reach = TAP_REACH / xf.scale;
    let h = cadcraft_engine::select::pick(&st.doc, &st.edit_space(), raw, reach)?;
    let prims = st.doc.entity(h)?.kind.prims();
    // The primitive the tap is on (a polyline is many segments).
    let near = |p: &Prim| -> Option<(f64, Vec2)> {
        let q = match p {
            Prim::Seg(s) => s.closest(raw),
            Prim::Circle(c) => {
                let d = raw - c.center;
                if d.len() > 0.0 { c.center + d.normalized() * c.radius } else { c.center }
            }
            Prim::Ellipse(e) => e.center,
            Prim::Point(p) => *p,
            _ => return None,
        };
        Some((q.dist(raw), q))
    };
    let (prim, nearest) = prims.iter().filter_map(|p| near(p).map(|(d, q)| (d, p, q))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, p, q)| (p, q))?;
    let mut out: Vec<(&'static str, Vec2)> = match prim {
        Prim::Seg(s) => {
            let mut v = vec![("START จุดเริ่ม", s.start()), ("MID กึ่งกลาง", s.mid()), ("END ปลาย", s.end())];
            if let Segment::Arc { arc, .. } = s {
                v.push(("CEN ศูนย์กลาง", arc.center));
            }
            v
        }
        Prim::Circle(c) => vec![("CEN ศูนย์กลาง", c.center)],
        Prim::Ellipse(e) => vec![("CEN ศูนย์กลาง", e.center)],
        Prim::Point(p) => vec![("NODE จุด", *p)],
        _ => Vec::new(),
    };
    // The nearest point is offered only when it is not one of the others already.
    if !matches!(prim, Prim::Point(_) | Prim::Ellipse(_)) && out.iter().all(|(_, q)| q.dist(nearest) > reach / 2.0) {
        out.push(("NEAR บนเส้น", nearest));
    }
    out.retain(|(_, p)| p.x.is_finite() && p.y.is_finite());
    (!out.is_empty()).then_some(out)
}

/// Give a chosen point to the command. On a tablet the second point of a LINE ends it, so the
/// next tap begins a new line instead of continuing from this end.
pub fn place_point(app: &mut CadApp, input: Input) {
    let tablet = app.canvas.device_mode != crate::canvas::DeviceMode::Desktop;
    let line_end =
        tablet && app.session.running.as_ref().is_some_and(|r| r.id == "line") && app.session.current_prompt().and_then(|p| p.base).is_some();
    match app.session.input(input) {
        Err(e) => app.session.echo(e.to_string()),
        Ok(()) if line_end && app.session.running.as_ref().is_some_and(|r| r.id == "line") => {
            let _ = app.session.input(Input::Enter);
            app.start("line");
        }
        Ok(()) => {}
    }
}

/// Draw the open menu: a marker on each choice in the drawing and a button for it beside the
/// tap. Picking one places that point; ✖ or Esc closes the menu without placing anything.
pub fn menu(app: &mut CadApp, ui: &mut egui::Ui, rect: Rect, xf: &Xf) {
    let Some(choice) = app.canvas.point_choice.clone() else { return };
    let accent = Color32::from_rgb(255, 190, 0);
    let painter = ui.painter_at(rect);
    for (label, p) in &choice.options {
        let s = xf.to_screen(*p);
        painter.circle_stroke(s, 7.0, Stroke::new(2.0, accent));
        painter.circle_filled(s, 2.5, accent);
        let short = label.split(' ').next().unwrap_or(label);
        painter.text(s + vec2(9.0, -9.0), egui::Align2::LEFT_BOTTOM, short, egui::FontId::proportional(11.0), accent);
    }

    let w = 168.0;
    let h = 36.0 * (choice.options.len() as f32 + 1.0) + 12.0;
    let x = if choice.screen.x + 24.0 + w < rect.right() - 8.0 { choice.screen.x + 24.0 } else { choice.screen.x - 24.0 - w };
    let y = (choice.screen.y - h / 2.0).clamp(rect.top() + 45.0, (rect.bottom() - h - 56.0).max(rect.top() + 45.0));
    let mut picked = None;
    let mut close = false;
    egui::Area::new(egui::Id::new("tablet_point_choice")).order(egui::Order::Foreground).fixed_pos(pos2(x.max(rect.left() + 8.0), y)).show(
        ui.ctx(),
        |ui| {
            egui::Frame::NONE
                .fill(Color32::from_rgba_premultiplied(20, 26, 38, 250))
                .stroke(Stroke::new(1.5, accent))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(w - 12.0);
                    ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("เลือกจุด").strong().color(accent));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(RichText::new("✖").color(Color32::GRAY)).clicked() {
                                close = true;
                            }
                        });
                    });
                    for (label, p) in &choice.options {
                        let btn = egui::Button::new(RichText::new(*label).size(13.0).color(Color32::WHITE))
                            .fill(Color32::from_white_alpha(22))
                            .corner_radius(egui::CornerRadius::same(7))
                            .min_size(vec2(w - 12.0, 32.0));
                        if ui.add(btn).clicked() {
                            picked = Some(*p);
                        }
                    }
                });
        },
    );
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    if let Some(p) = picked {
        app.canvas.point_choice = None;
        place_point(app, Input::Point(p));
        ui.ctx().request_repaint();
    } else if close {
        app.canvas.point_choice = None;
        ui.ctx().request_repaint();
    }
}
