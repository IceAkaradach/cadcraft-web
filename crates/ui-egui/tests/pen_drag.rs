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

/// By default on a tablet, letting go pauses with the keypad showing the length actually dragged (not the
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
        base_hit: None,
        current_point: Vec2::new(7.0, 0.0),
        end_hit: None,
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
            base_hit: None,
            current_point: Vec2::new(1.0, 0.0),
            end_hit: None,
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

/// With "place on release" chosen, lifting the pen places the stroke where it was let go, with
/// no keypad. Each stroke is its own line, starting where the pen went down: one that starts
/// next to the previous end is NOT joined to it unless an object snap says so.
#[test]
fn tablet_strokes_are_independent_lines() {
    let mut h = harness(DeviceMode::Tablet);
    h.state_mut().canvas.pen_place_on_release = true;
    h.state_mut().start("line");
    h.run_steps(2);
    drag(&mut h, Vec2::new(10.0, 10.0), Vec2::new(40.0, 10.0));
    assert!(h.state().canvas.pen_drag.is_none(), "no keypad");
    // Ready for a new first point, still in LINE.
    assert_eq!(h.state().session.running.as_ref().map(|r| r.id.as_str()), Some("line"));
    assert!(h.state().session.current_prompt().and_then(|p| p.base).is_none(), "the stroke closed its line");
    // Start just beside the previous end (object snaps are off in this harness).
    drag(&mut h, Vec2::new(41.0, 11.0), Vec2::new(41.0, 30.0));
    let got = lines(h.state());
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got[0].0.near(Vec2::new(10.0, 10.0), 0.5) && got[0].1.near(Vec2::new(40.0, 10.0), 0.5), "{got:?}");
    assert!(got[1].0.near(Vec2::new(41.0, 11.0), 0.5), "starts where the pen went down: {got:?}");
    assert!(!got[1].0.near(got[0].1, 0.5), "not joined to the previous end: {got:?}");
}

/// Tapping a LINE on a tablet: every two taps make one line, and the third tap starts a new
/// line where it lands instead of continuing from the last end.
#[test]
fn tablet_taps_make_independent_lines() {
    let mut h = harness(DeviceMode::Tablet);
    h.state_mut().start("line");
    h.run_steps(2);
    for p in [Vec2::new(10.0, 10.0), Vec2::new(40.0, 10.0), Vec2::new(10.0, 30.0), Vec2::new(40.0, 30.0)] {
        click(&mut h, p);
    }
    let got = lines(h.state());
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got[1].0.near(Vec2::new(10.0, 30.0), 0.5) && got[1].1.near(Vec2::new(40.0, 30.0), 0.5), "{got:?}");
    assert_eq!(h.state().session.running.as_ref().map(|r| r.id.as_str()), Some("line"));
}

/// The keypad opens after a stroke but never has to be dismissed: starting the next stroke
/// places the open one as drawn, and the new one starts where the pen goes down.
#[test]
fn tablet_next_stroke_places_the_open_keypad_stroke() {
    let mut h = harness(DeviceMode::Tablet);
    h.state_mut().start("line");
    h.run_steps(2);
    drag(&mut h, Vec2::new(10.0, 10.0), Vec2::new(40.0, 10.0));
    assert!(h.state().canvas.pen_drag.as_ref().is_some_and(|pd| pd.is_paused), "keypad open");
    drag(&mut h, Vec2::new(10.0, 30.0), Vec2::new(40.0, 30.0));
    let got = lines(h.state());
    assert_eq!(got.len(), 1, "first stroke placed: {got:?}");
    assert!(got[0].0.near(Vec2::new(10.0, 10.0), 0.5) && got[0].1.near(Vec2::new(40.0, 10.0), 0.5), "{got:?}");
    // A tap on the drawing places the second one too.
    click(&mut h, Vec2::new(80.0, 80.0));
    let got = lines(h.state());
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got[1].0.near(Vec2::new(10.0, 30.0), 0.5) && got[1].1.near(Vec2::new(40.0, 30.0), 0.5), "{got:?}");
}

/// Tapping an object while DIST asks for a point offers its start, midpoint and end; the
/// chosen one is the point measured from, exactly.
#[test]
fn tablet_tap_on_a_line_offers_its_points() {
    let mut h = harness(DeviceMode::Tablet);
    h.state_mut().session.execute("line", &json!({"points": [[20, 40], [60, 40]]})).unwrap();
    h.state_mut().start("dist");
    h.run_steps(2);
    click(&mut h, Vec2::new(30.0, 40.3));
    let choice = h.state().canvas.point_choice.clone().expect("menu open");
    let mid = choice.options.iter().find(|(l, _)| l.starts_with("MID")).map(|(_, p)| *p).expect("MID offered");
    assert!(mid.near(Vec2::new(40.0, 40.0), 1e-9), "{mid:?}");
    assert!(choice.options.iter().any(|(l, p)| l.starts_with("START") && p.near(Vec2::new(20.0, 40.0), 1e-9)));
    assert!(choice.options.iter().any(|(l, p)| l.starts_with("END") && p.near(Vec2::new(60.0, 40.0), 1e-9)));
    // Picking places that point: DIST now measures from the midpoint.
    h.state_mut().canvas.point_choice = None;
    cadcraft_ui_egui::point_choice::place_point(h.state_mut(), cadcraft_engine::Input::Point(mid));
    h.run_steps(2);
    let base = h.state().session.current_prompt().and_then(|p| p.base);
    assert!(base.is_some_and(|b| b.near(Vec2::new(40.0, 40.0), 1e-9)), "{base:?}");
    // A tap on empty drawing places directly, no menu.
    click(&mut h, Vec2::new(90.0, 90.0));
    assert!(h.state().canvas.point_choice.is_none());
}

/// With an object snap on, the user decides where a stroke attaches: both ends land exactly on
/// the snapped points (here the ends of a line already in the drawing).
#[test]
fn tablet_stroke_ends_follow_the_object_snaps() {
    let mut h = harness(DeviceMode::Tablet);
    h.state_mut().session.execute("line", &json!({"points": [[20, 60], [60, 60]]})).unwrap();
    h.state_mut().session.settings.osmode = cadcraft_engine::snap::mode::END;
    h.state_mut().canvas.pen_place_on_release = true;
    h.state_mut().start("line");
    h.run_steps(2);
    drag(&mut h, Vec2::new(20.6, 60.5), Vec2::new(59.5, 60.6));
    let got = lines(h.state());
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got[1].0.near(Vec2::new(20.0, 60.0), 1e-9), "start snapped: {:?}", got[1]);
    assert!(got[1].1.near(Vec2::new(60.0, 60.0), 1e-9), "end snapped: {:?}", got[1]);
}

/// Every symbol the touch interface shows exists in the fonts the web build ships (egui's own
/// plus Noto Sans Thai); a missing one draws as an empty box on an iPad.
#[test]
fn touch_ui_symbols_render_in_the_web_fonts() {
    let ctx = egui::Context::default();
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("thai-ui".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../src/NotoSansThai.ttf"))));
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.get_mut(&family).unwrap().push("thai-ui".into());
    }
    ctx.set_fonts(fonts);
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    // Symbols inside string literals of the touch / tablet interface.
    let mut wanted = std::collections::BTreeSet::new();
    for src in [include_str!("../src/canvas.rs"), include_str!("../src/chrome.rs")] {
        for line in src.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for (i, lit) in line.split('"').enumerate() {
                if i % 2 == 1 {
                    wanted.extend(lit.chars().filter(|c| !c.is_ascii() && !('\u{0E00}'..='\u{0E7F}').contains(c)));
                }
            }
        }
    }
    ctx.fonts_mut(|view| {
        let mut font = view.fonts.font(&egui::FontFamily::Proportional);
        let have = font.characters();
        let missing: String = wanted.iter().filter(|c| !have.contains_key(c)).collect();
        assert!(missing.is_empty(), "no glyph for {missing:?}");
    });
}
