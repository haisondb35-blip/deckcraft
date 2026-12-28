//! Keys typed in the AI Assistant's message box stay in the box.
//!
//! Typed into the box, a key must not reach the slide: Delete and Backspace delete the selected shapes there, and a
//! letter starts typing into them. Each test opens the pane, clicks in the box with the mouse and types as a keyboard
//! does (a key press, then its text), then reads back the box and the slide.

use deckcraft_engine::Session;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;

use crate::{Services, SlideApp};

type H = Harness<'static, SlideApp>;

/// A blank slide with two selected shapes and the assistant pane open.
fn harness() -> H {
    let mut s = Session::with_new();
    s.execute("slide.new", &json!({"layout": "blank"})).unwrap();
    let mut ids = Vec::new();
    for i in 0..2 {
        ids.push(s.execute("shape.insert", &json!({"preset": "rect", "rect": [40.0 + 200.0 * f64::from(i), 80, 150, 100]})).unwrap()["id"].clone());
    }
    s.execute("edit.select", &json!({"ids": ids})).unwrap();
    let mut h = crate::test_harness::harness_with(
        s,
        Services::default(),
        Harness::builder().with_size(egui::vec2(1400.0, 900.0)).with_step_dt(1.0 / 60.0),
        |_| {},
    );
    h.state_mut().run("view.pane", json!({"pane": "assistant"})).unwrap();
    h.run_steps(4);
    h
}

fn shapes(h: &H) -> usize {
    h.state().session.active().and_then(|d| d.current_slide()).map_or(0, |s| s.shapes.len())
}

/// A mouse click in the box, as a person makes it.
fn click_the_box(h: &mut H) {
    let rect =
        h.query_all_by_role(Role::MultilineTextInput).next().expect("the assistant's message box").accesskit_node().raw_bounds().expect("bounds");
    let at = egui::pos2(((rect.x0 + rect.x1) / 2.0) as f32, ((rect.y0 + rect.y1) / 2.0) as f32);
    h.hover_at(at);
    h.run_steps(1);
    h.event(Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run_steps(1);
    h.event(Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

/// One key as a keyboard sends it: the press, the text it types (if any), the release.
fn type_key(h: &mut H, key: Key, text: Option<&str>) {
    h.event(Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE });
    if let Some(text) = text {
        h.event(Event::Text(text.into()));
    }
    h.run_steps(1);
    h.event(Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(1);
}

fn type_text(h: &mut H, text: &str) {
    for c in text.chars() {
        let key = Key::from_name(&c.to_ascii_uppercase().to_string()).unwrap_or(Key::Space);
        type_key(h, key, Some(&c.to_string()));
    }
}

#[test]
fn letters_typed_in_the_box_go_in_the_box() {
    let mut h = harness();
    let before = shapes(&h);
    click_the_box(&mut h);
    type_text(&mut h, "them slide moi");
    assert_eq!(h.state().assistant.input, "them slide moi", "every letter went into the box");
    assert_eq!(shapes(&h), before, "the shapes are all there");
}

#[test]
fn backspace_and_delete_in_the_box_edit_the_text_not_the_shapes() {
    let mut h = harness();
    let before = shapes(&h);
    click_the_box(&mut h);
    type_text(&mut h, "abc");
    type_key(&mut h, Key::Backspace, None);
    type_key(&mut h, Key::ArrowLeft, None);
    type_key(&mut h, Key::Delete, None);
    assert_eq!(h.state().assistant.input, "a", "Backspace and Delete edited the box");
    assert_eq!(shapes(&h), before, "no shape was deleted");
}
