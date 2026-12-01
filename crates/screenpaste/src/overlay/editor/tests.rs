use screenpaste_core::color::Color;
use screenpaste_core::editor::annotation::{
    Annotation, AnnotationId, AnnotationKind, ShapeStyle, StrokeStyle,
};
use screenpaste_core::editor::tool_defaults::ToolDefaults;
use screenpaste_core::editor::tool_kind::{ShapeKind, ToolKind};
use screenpaste_core::geom::{Point, Rect};
use screenpaste_core::input::key::Key;
use screenpaste_core::settings::app_settings::AppSettings;

use super::Editor;
use super::draw::Press;
use super::handles::HandleKind;

fn editor(tool: ToolKind) -> Editor {
    let mut e = Editor::new(ToolDefaults::from_settings(&AppSettings::default()));
    e.tool = tool;
    e.set_region(Rect::new(0.0, 0.0, 1000.0, 1000.0));
    e
}

fn p(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

fn drag(e: &mut Editor, from: Point, to: Point) {
    e.press(from, false, false, false);
    e.drag_to(to, false);
    e.release(to, false);
}

fn filled_square(at: f64) -> Annotation {
    Annotation::new(AnnotationKind::Shape {
        frame: Rect::new(at, at, 20.0, 20.0),
        style: ShapeStyle {
            kind: ShapeKind::Rectangle,
            filled: true,
            color: Color::BLACK,
            width: 3.0,
        },
    })
}

fn ids(e: &Editor) -> Vec<AnnotationId> {
    e.doc.list.iter().map(|a| a.id).collect()
}

fn numbers(e: &Editor) -> Vec<i32> {
    e.doc
        .list
        .iter()
        .filter_map(|a| match a.kind {
            AnnotationKind::Number { spec, .. } => Some(spec.number),
            _ => None,
        })
        .collect()
}

#[test]
fn a_shape_drag_adds_one_undoable_shape() {
    let mut e = editor(ToolKind::Shape);
    drag(&mut e, p(10.0, 10.0), p(50.0, 40.0));
    assert_eq!(e.doc.list.len(), 1);
    assert_eq!(e.doc.list[0].bounds(), Rect::new(10.0, 10.0, 40.0, 30.0));
    e.undo();
    assert!(e.doc.list.is_empty());
    e.redo();
    assert_eq!(e.doc.list.len(), 1);
}

#[test]
fn a_click_with_a_frame_tool_draws_nothing() {
    let mut e = editor(ToolKind::Blur);
    drag(&mut e, p(10.0, 10.0), p(11.0, 11.0));
    assert!(e.doc.list.is_empty());
}

#[test]
fn with_no_tool_a_press_on_empty_space_is_left_to_the_region() {
    let mut e = editor(ToolKind::None);
    assert_eq!(e.press(p(5.0, 5.0), false, false, false), Press::Empty);
}

#[test]
fn pressing_an_annotation_moves_it_as_one_step() {
    let mut e = editor(ToolKind::Shape);
    e.add(filled_square(0.0));
    drag(&mut e, p(5.0, 5.0), p(15.0, 25.0));
    assert_eq!(e.doc.list[0].bounds(), Rect::new(10.0, 20.0, 20.0, 20.0));
    e.undo();
    assert_eq!(e.doc.list[0].bounds(), Rect::new(0.0, 0.0, 20.0, 20.0));
}

#[test]
fn shift_keeps_a_move_on_one_axis() {
    let mut e = editor(ToolKind::None);
    e.add(filled_square(0.0));
    e.press(p(5.0, 5.0), false, false, false);
    e.drag_to(p(25.0, 8.0), true);
    e.release(p(25.0, 8.0), true);
    assert_eq!(e.doc.list[0].bounds(), Rect::new(20.0, 0.0, 20.0, 20.0));
}

#[test]
fn a_ctrl_drag_copies_the_annotation_above_it_as_one_step() {
    let mut e = editor(ToolKind::None);
    let original = e.add(filled_square(0.0));
    e.press(p(5.0, 5.0), false, true, false);
    e.drag_to(p(45.0, 5.0), false);
    e.release(p(45.0, 5.0), false);
    assert_eq!(e.doc.list.len(), 2);
    assert_eq!(e.doc.list[0].id, original);
    assert_eq!(e.doc.list[1].bounds(), Rect::new(40.0, 0.0, 20.0, 20.0));
    e.undo();
    assert_eq!(ids(&e), vec![original]);
}

#[test]
fn numbers_count_up_and_undo_gives_the_number_back() {
    let mut e = editor(ToolKind::Number);
    e.press(p(10.0, 10.0), false, false, false);
    e.press(p(100.0, 10.0), false, false, false);
    assert_eq!(numbers(&e), vec![1, 2]);
    e.undo();
    assert_eq!(e.doc.numbers.next(), 2);
    e.press(p(200.0, 10.0), false, false, false);
    assert_eq!(numbers(&e), vec![1, 2]);
}

#[test]
fn clear_all_is_one_step_and_restarts_the_numbers() {
    let mut e = editor(ToolKind::Number);
    e.press(p(1.0, 1.0), false, false, false);
    e.press(p(50.0, 1.0), false, false, false);
    e.clear_all();
    assert!(e.doc.list.is_empty());
    assert_eq!(e.doc.numbers.next(), 1);
    e.undo();
    assert_eq!(e.doc.list.len(), 2);
    assert_eq!(e.doc.numbers.next(), 3);
}

#[test]
fn the_layers_keep_the_csharp_order() {
    let mut e = editor(ToolKind::None);
    let blur = e.add(e.new_blur(Rect::new(0.0, 0.0, 50.0, 50.0)));
    let shape = e.add(filled_square(100.0));
    assert_eq!(ids(&e), vec![shape, blur]);
}

#[test]
fn the_eraser_removes_what_it_touches_and_undo_restores_the_order() {
    let mut e = editor(ToolKind::Eraser);
    for x in [0.0, 100.0] {
        e.add(Annotation::new(AnnotationKind::Stroke {
            points: vec![p(x, 0.0), p(x, 50.0)],
            style: StrokeStyle {
                color: Color::BLACK,
                width: 4.0,
                highlighter: false,
            },
        }));
    }
    let before = ids(&e);
    e.press(p(0.0, 20.0), false, false, false);
    e.release(p(0.0, 20.0), false);
    assert_eq!(e.doc.list.len(), 1);
    e.undo();
    assert_eq!(ids(&e), before);
}

#[test]
fn typed_text_becomes_an_annotation_and_empty_text_does_not() {
    let mut e = editor(ToolKind::Text);
    e.press(p(5.0, 5.0), false, false, false);
    e.commit_text();
    assert!(e.doc.list.is_empty());
    e.press(p(5.0, 5.0), false, false, false);
    for c in "hi".chars() {
        e.type_char(c);
    }
    if let Some(t) = &mut e.text {
        assert!(t.key(Key::Back, false));
        assert!(t.key(Key::Left, false));
        t.insert("o");
    }
    e.commit_text();
    assert!(matches!(&e.doc.list[0].kind, AnnotationKind::Text { text, .. } if text == "oh"));
}

#[test]
fn retyping_a_text_is_one_step() {
    let mut e = editor(ToolKind::Text);
    e.press(p(5.0, 5.0), false, false, false);
    e.type_char('a');
    e.commit_text();
    let id = e.doc.list[0].id;
    e.reopen_text(id);
    e.type_char('b');
    e.commit_text();
    assert!(matches!(&e.doc.list[0].kind, AnnotationKind::Text { text, .. } if text == "ab"));
    assert_eq!(e.doc.list[0].id, id);
    e.undo();
    assert!(matches!(&e.doc.list[0].kind, AnnotationKind::Text { text, .. } if text == "a"));
}

#[test]
fn a_restyle_run_is_one_undo_step() {
    let mut e = editor(ToolKind::Shape);
    let id = e.add(filled_square(0.0));
    e.select(id);
    for w in [4.0, 5.0, 6.0] {
        e.change_shape(|s| ShapeStyle { width: w, ..s });
    }
    assert_eq!(e.current_shape_style().width, 6.0);
    assert_eq!(e.defaults.shape_width, 6.0);
    e.undo();
    assert_eq!(e.current_shape_style().width, 3.0);
}

#[test]
fn paste_puts_each_copy_further_on() {
    let mut e = editor(ToolKind::None);
    let id = e.add(filled_square(0.0));
    e.select(id);
    assert!(e.copy_selected());
    e.paste_copied();
    e.paste_copied();
    let xs: Vec<f64> = e.doc.list.iter().map(|a| a.bounds().x).collect();
    assert_eq!(xs, vec![0.0, 10.0, 20.0]);
}

#[test]
fn a_line_tool_click_starts_a_strip_finished_as_one_line() {
    let mut e = editor(ToolKind::Line);
    e.press(p(0.0, 0.0), false, false, false);
    e.release(p(0.0, 0.0), false);
    assert!(e.strip.is_some());
    e.press(p(100.0, 0.0), false, false, false);
    e.press(p(100.0, 100.0), false, false, false);
    e.finish_strip();
    assert!(e.strip.is_none());
    assert!(
        matches!(&e.doc.list[0].kind, AnnotationKind::Line { points, .. } if points.len() == 3)
    );
}

#[test]
fn a_box_handle_resizes_the_selected_shape_as_one_step() {
    let mut e = editor(ToolKind::None);
    let id = e.add(filled_square(100.0));
    e.select(id);
    let se = e
        .handles(8.0)
        .into_iter()
        .find(|h| h.kind == HandleKind::Box && h.index == 7)
        .map(|h| h.rect.center());
    let Some(grab) = se else {
        unreachable!("a shape has 8 box handles")
    };
    let spot = e.handle_at(grab, 8.0);
    assert!(spot.is_some());
    if let Some(spot) = spot {
        e.begin_handle(spot, grab);
    }
    e.drag_to(p(grab.x + 10.0, grab.y + 10.0), false);
    e.release(p(grab.x + 10.0, grab.y + 10.0), false);
    assert_eq!(e.doc.list[0].bounds(), Rect::new(100.0, 100.0, 30.0, 30.0));
    e.undo();
    assert_eq!(e.doc.list[0].bounds(), Rect::new(100.0, 100.0, 20.0, 20.0));
}

#[test]
fn held_arrows_move_the_selection_as_one_step() {
    let mut e = editor(ToolKind::None);
    let id = e.add(filled_square(0.0));
    e.select(id);
    e.nudge_selected(1.0, 0.0);
    e.nudge_selected(1.0, 0.0);
    e.commit_nudge();
    assert_eq!(e.doc.list[0].bounds().x, 2.0);
    e.undo();
    assert_eq!(e.doc.list[0].bounds().x, 0.0);
}

#[test]
fn width_steps_follow_the_editing_tool() {
    let mut e = editor(ToolKind::MarkerPen);
    let before = e.defaults.pen_width;
    let note = e.step_width(1);
    assert_eq!(note.map(|n| n.value), Some(before + 1.0));
    e.tool = ToolKind::Sticker;
    assert!(e.step_width(1).is_none());
}

#[test]
fn ctrl_z_in_the_box_takes_back_a_run_of_typing_then_gives_up() {
    let mut e = editor(ToolKind::Text);
    e.press(p(5.0, 5.0), false, false, false);
    for c in "ab".chars() {
        e.type_char(c);
    }
    let t = e.text.as_mut().expect("the text tool opened a box");
    assert!(t.key(Key::Back, false));
    assert!(t.undo_typing());
    assert_eq!(t.text, "ab");
    assert!(t.undo_typing());
    assert_eq!(t.text, "");
    assert!(!t.undo_typing());
}

#[test]
fn magnifier_sources_are_pulled_back_into_a_smaller_region() {
    let mut e = editor(ToolKind::Magnify);
    drag(&mut e, p(400.0, 400.0), p(450.0, 450.0));
    e.set_region(Rect::new(0.0, 0.0, 300.0, 300.0));
    e.clamp_magnifier_sources();
    let source = match &e.doc.list[0].kind {
        AnnotationKind::Magnify { spec, .. } => spec.source,
        _ => unreachable!("a magnifier was drawn"),
    };
    assert!(Rect::new(0.0, 0.0, 300.0, 300.0).contains_rect(&source));
}
