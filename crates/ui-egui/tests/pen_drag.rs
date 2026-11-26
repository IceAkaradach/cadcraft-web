//! Pen / finger drag-to-dimension on touch devices, and that it stays out of the way of a mouse.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{Drawing, EntityKind, Space};
use cadcraft_engine::geom::Vec2;
use cadcraft_ui_egui::canvas::{DeviceMode, PenDragState, apply_pen_drag};
use cadcraft_ui_egui::{CadApp, Services};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::Harness;
use serde_json::json;

fn session() -> Session {
    let mut session = Session::empty();
    session.open_drawing(Drawing::new_metric(), "Pen drag", None);
    session.execute("view.set", &json!({"center":[50,50],"height":100})).unwrap();
    session.settings.osmode = 0;
    session.settings.snapmode = false;
    session.settings.orthomode = false;
    session.settings.dynmode = false;
    session
}

fn harness(mode: DeviceMode) -> Harness<'static, CadApp> {
    let mut app = CadApp::new(session(), Services::default());
    app.apply_device_mode(mode);
    app.canvas.show_platform_picker = false;
    app.canvas.zoom_pending = false;
    let mut h = Harness::builder().with_size(vec2(1600.0, 1000.0)).build_ui_state(
        |ui, app: &mut CadApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(5);
    h
}

fn screen(h: &Harness<'_, CadApp>, p: Vec2) -> Pos2 {
    h.state().canvas.xf.unwrap().to_screen(p)
}

fn button(h: &mut Harness<'_, CadApp>, pos: Pos2, pressed: bool) {
    h.event(Event::PointerMoved(pos));
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
}

fn click(h: &mut Harness<'_, CadApp>, at: Vec2) {
    let pos = screen(h, at);
    button(h, pos, true);
    h.run_steps(1);
    button(h, pos, false);
    h.run_steps(2);
}

/// Press at `from`, move in steps to `to`, release there.
fn drag(h: &mut Harness<'_, CadApp>, from: Vec2, to: Vec2) {
    let (a, b) = (screen(h, from), screen(h, to));
    button(h, a, true);
    h.run_steps(1);
    for k in 1..=8 {
        let t = k as f32 / 8.0;
        h.event(Event::PointerMoved(a + (b - a) * t));
        h.run_steps(1);
    }
    button(h, b, false);
    h.run_steps(2);
}

fn key(h: &mut Harness<'_, CadApp>, k: Key) {
    for pressed in [true, false] {
        h.event(Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
    }
    h.run_steps(2);
}

fn lines(app: &CadApp) -> Vec<(Vec2, Vec2)> {
    let st = app.session.state().unwrap();
    st.doc
        .space(&Space::Model)
        .unwrap()
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((l.a.xy(), l.b.xy())),
            _ => None,
        })
        .collect()
}

/// On the desktop a mouse drag during LINE places its point on release and leaves no pen-drag
/// state behind (which used to freeze the cursor and turn the next Enter into an extra point).
#[test]
fn desktop_drag_leaves_no_pen_drag_behind() {
    let mut h = harness(DeviceMode::Desktop);
    h.state_mut().start("line");
    h.run_steps(2);
    click(&mut h, Vec2::new(10.0, 10.0));
    drag(&mut h, Vec2::new(30.0, 10.0), Vec2::new(40.0, 10.0));
    assert!(h.state().canvas.pen_drag.is_none(), "a mouse drag must not open the pen keypad");
    let got = lines(h.state());
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].1.near(Vec2::new(40.0, 10.0), 0.5), "{got:?}");
    // Enter ends LINE; it must not add a segment from stale drag state.
    key(&mut h, Key::Enter);
    assert!(h.state().session.running.is_none());
    assert_eq!(lines(h.state()).len(), 1);
}

/// On a tablet, letting go pauses with the keypad showing the length actually dragged (not the
/// few pixels of the first drag frame); Enter places the segment at that length.
#[test]
fn tablet_keypad_starts_from_the_dragged_length() {
    let mut h = harness(DeviceMode::Tablet);
    h.state_mut().start("line");
    h.run_steps(2);
    drag(&mut h, Vec2::new(10.0, 10.0), Vec2::new(40.0, 10.0));
    let pd = h.state().canvas.pen_drag.clone().expect("keypad open after release");
    assert!(pd.is_paused);
    let shown: f64 = pd.distance_input.parse().unwrap();
    assert!((shown - 30.0).abs() < 1.0, "keypad shows {shown}, dragged 30");
    key(&mut h, Key::Enter);
    assert!(h.state().canvas.pen_drag.is_none());
    let got = lines(h.state());
    assert_eq!(got.len(), 1, "{got:?}");
    assert!((got[0].0.dist(got[0].1) - 30.0).abs() < 1.0, "{got:?}");
}

/// The typed length is what gets placed, along the dragged angle.
#[test]
fn typed_length_is_placed_along_the_drag() {
    let mut app = CadApp::new(session(), Services::default());
    app.start("line");
    let state = PenDragState {
        base: Vec2::new(0.0, 0.0),
        current_point: Vec2::new(7.0, 0.0),
        screen_pos: Pos2::ZERO,
        distance: 7.0,
        angle_rad: 0.0,
        distance_input: "25".into(),
        is_first_digit: false,
        needs_first_point: true,
        is_paused: true,
    };
    apply_pen_drag(&mut app, &state);
    let got = lines(&app);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].1.near(Vec2::new(25.0, 0.0), 1e-9), "{got:?}");
}

/// Hostile keypad text (infinite, NaN, negative, garbage) places nothing and never panics.
#[test]
fn hostile_keypad_values_place_nothing() {
    let mut app = CadApp::new(session(), Services::default());
    app.start("line");
    for text in ["1e400", "NaN", "inf", "-5", "0", "", "abc"] {
        let state = PenDragState {
            base: Vec2::new(0.0, 0.0),
            current_point: Vec2::new(1.0, 0.0),
            screen_pos: Pos2::ZERO,
            distance: 1.0,
            angle_rad: 0.0,
            distance_input: text.into(),
            is_first_digit: false,
            needs_first_point: true,
            is_paused: true,
        };
        apply_pen_drag(&mut app, &state);
    }
    assert!(lines(&app).is_empty());
}

/// During MOVE, a drag that starts away from the base point continues from the base point: it
/// must not end MOVE with Enter (which would move the objects by the base point itself).
#[test]
fn tablet_move_drag_never_restarts_the_command() {
    let mut h = harness(DeviceMode::Tablet);
    h.state_mut().session.execute("line", &json!({"points": [[60, 60], [70, 60]]})).unwrap();
    let all = h.state().session.doc().unwrap().model.handles();
    h.state_mut().session.set_selection(all);
    h.state_mut().start("move");
    h.run_steps(2);
    // Base point, then a drag far from it.
    h.state_mut().session.input(cadcraft_engine::Input::Point(Vec2::new(60.0, 60.0))).unwrap();
    h.run_steps(2);
    drag(&mut h, Vec2::new(20.0, 20.0), Vec2::new(30.0, 20.0));
    let pd = h.state().canvas.pen_drag.clone().expect("keypad open");
    assert!(!pd.needs_first_point, "MOVE continues from its base point");
    assert!(pd.base.near(Vec2::new(60.0, 60.0), 1e-9));
    assert_eq!(h.state().session.running.as_ref().map(|r| r.id.as_str()), Some("move"));
    // The line hasn't moved yet.
    assert!(lines(h.state())[0].0.near(Vec2::new(60.0, 60.0), 1e-9));
}
