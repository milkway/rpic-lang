use super::*;
use crate::parser::{parse, parse_in_dir};

fn draw(src: &str) -> Drawing {
    eval(&parse(src).unwrap()).unwrap()
}

fn scalar(src: &str) -> ER<f64> {
    let prog = parse(&format!("x = {src}")).unwrap();
    let mut st = State::new();
    st.eval_stmts(&prog.stmts)?;
    Ok(st.vars["x"])
}

fn assert_box_size(shape: &Shape, want_w: f64, want_h: f64) {
    let Shape::Box { w, h, .. } = shape else {
        panic!()
    };
    assert!((*w - want_w).abs() < 1e-9, "w = {w}, want {want_w}");
    assert!((*h - want_h).abs() < 1e-9, "h = {h}, want {want_h}");
}

const DEFAULT_STROKE_IN: f64 = 0.8 / 72.0;

#[test]
fn zero_iteration_for_body_is_never_parsed() {
    // #196: a dead loop body must not be parsed or macro-expanded —
    // the same deferred rule as dead `if` branches (dpic accepts both).
    let d = draw("for i = 1 to 0 do { bxo }\nbox");
    assert_eq!(d.shapes.len(), 1);

    // a recursive macro in a dead body must not hit the expansion guard
    let d = draw("define f { f() }\nfor i = 1 to 0 do { f() }\nbox");
    assert_eq!(d.shapes.len(), 1);

    // a backwards `by` range that yields no iterations counts too
    let d = draw("for i = 5 to 1 do { bxo }\nbox");
    assert_eq!(d.shapes.len(), 1);
}

#[test]
fn recursive_macro_expansion_stays_fast() {
    // #373: substitute() tagged every emitted token with its own deep copy
    // of the argument lists, and argument tokens carry the previous level's
    // frames — so token size grew ~|args|^depth. man36's tree(4,…) took
    // 4.4 s and depth 6 ran for hours. With the shared-Arc frame this
    // compiles in milliseconds; a regression hangs the suite visibly.
    let d = draw(
        "circlerad = 0.2\n\
         define tree {[\n\
           if $1 <= 1 then {\n\
             N: circle sprintf(\"%g\",$2)\n\
           } else {\n\
             L: tree($1-1, int(($2)/10))\n\
             R: tree($1-1, ($2)-11) with .w at L.e+(0.1,0)\n\
             N: circle sprintf(\"%g\",$2) with .s at 0.5<L.ne,R.nw>+(0,0.1)\n\
             line from N to L.N chop\n\
             line from N to R.N chop\n\
           }\n\
         ]}\n\
         tree(6,1000)",
    );
    assert_eq!(d.shapes.len(), 125); // 63 node circles + 62 connecting lines
}

#[test]
fn executed_for_body_still_reports_errors_with_structure() {
    let e = eval(&parse("for i = 1 to 2 do { bxo }").unwrap()).unwrap_err();
    assert!(e.msg.contains("expected an object"), "{e}");
    let info = e.info.expect("structured info");
    assert_eq!(info.kind, "expected_token");
    assert_eq!(info.hint.as_deref(), Some("did you mean `box`?"));
}

#[test]
fn pipeline_chains_left_to_right() {
    let d = draw(".PS\nellipse \"document\"\narrow\nbox \"PIC\"\narrow\nbox \"TROFF\"\n.PE");
    // 5 shapes
    assert_eq!(d.shapes.len(), 5);
    // first ellipse centered at (0.375, 0): ellipsewid/2
    if let Shape::Ellipse { c, .. } = &d.shapes[0] {
        assert!((c.x - 0.375).abs() < 1e-9, "ellipse x = {}", c.x);
        assert!(c.y.abs() < 1e-9);
    } else {
        panic!("expected ellipse");
    }
    // bbox grows to the right
    assert!(d.bbox.width() > 2.0);
    assert!((d.bbox.height() - (0.5 + DEFAULT_STROKE_IN)).abs() < 1e-9);
}

#[test]
fn box_at_absolute() {
    let d = draw("box ht 0.3 wid 0.5 at 1,2");
    let Shape::Box { c, w, h, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(*c, Point::new(1.0, 2.0));
    assert!((*w - 0.5).abs() < 1e-9 && (*h - 0.3).abs() < 1e-9);
}

#[test]
fn diamond_is_closed() {
    let d = draw("line up right then down right then down left then up left");
    let Shape::Path { pts, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(pts.len(), 5);
    // returns to start
    assert!(pts[0].dist(*pts.last().unwrap()) < 1e-9);
}

#[test]
fn close_line_marks_polygon_and_uses_bbox_center_anchor() {
    let d =
        draw("L: line right 1 then up 1 close\nbox wid .1 ht .1 at L.c\nbox wid .1 ht .1 at L.end");
    let Shape::Path { pts, closed, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(*closed);
    assert_eq!(pts.len(), 4);
    assert_eq!(pts[0], Point::ZERO);
    assert_eq!(pts[1], Point::new(1.0, 0.0));
    assert_eq!(pts[2], Point::new(1.0, 1.0));
    assert_eq!(pts[3], Point::ZERO);

    let Shape::Box { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert_eq!(*c, Point::new(0.5, 0.5));

    let Shape::Box { c, .. } = &d.shapes[2] else {
        panic!()
    };
    assert_eq!(*c, Point::ZERO);
}

#[test]
fn close_line_requires_three_vertices_and_ends_path() {
    let err = eval(&parse("line right close").unwrap()).unwrap_err();
    assert!(err.msg.contains("need at least 3 vertices"), "{err}");

    let err = eval(&parse("line right then up close then left").unwrap()).unwrap_err();
    assert!(err.msg.contains("polygon is closed"), "{err}");
}

#[test]
fn corners_and_labels() {
    let d = draw("A: box wid 1 ht 1 at 0,0\nbox wid 0.5 ht 0.5 with .sw at A.ne");
    // second box sw corner at A.ne (0.5,0.5) => its center at (0.75,0.75)
    let Shape::Box { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!(
        (c.x - 0.75).abs() < 1e-9 && (c.y - 0.75).abs() < 1e-9,
        "c = {c:?}"
    );
}

#[test]
fn circle_corner_anchors_are_on_the_circumference() {
    let d = draw("C: circle rad 1 at 0,0\nline from C.sw to C.ne");
    let Shape::Path { pts, .. } = &d.shapes[1] else {
        panic!()
    };
    let a = 1.0 / 2.0_f64.sqrt();
    assert_eq!(pts.len(), 2);
    assert!((pts[0].x + a).abs() < 1e-9 && (pts[0].y + a).abs() < 1e-9);
    assert!((pts[1].x - a).abs() < 1e-9 && (pts[1].y - a).abs() < 1e-9);
}

#[test]
fn type_specific_corner_anchors_match_dpic() {
    let d = draw("L: line from (0,0) to (1,0) then to (1,1)\ncircle rad .01 at L.nw");
    let Shape::Circle { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!(c.dist(Point::new(0.0, 0.0)) < 1e-9, "line nw = {c:?}");

    let d = draw("A: arc cw rad 0.5 from (0,0) to (0.5,0.5)\ncircle rad .01 at A.s");
    let Shape::Circle { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!(c.dist(Point::new(0.5, -0.5)) < 1e-9, "arc s = {c:?}");

    let d = draw("B: box wid 1 ht 1 rad 0.3 at (0,0)\ncircle rad .01 at B.ne");
    let Shape::Circle { c, .. } = &d.shapes[1] else {
        panic!()
    };
    let inset = 0.3 * (1.0 - FRAC_1_SQRT_2);
    let expected = Point::new(0.5 - inset, 0.5 - inset);
    assert!(c.dist(expected) < 1e-9, "rounded box ne = {c:?}");
}

#[test]
fn with_corner_uses_ellipse_geometry_for_placed_object() {
    let d = draw("ellipse; ellipse with .nw at last ellipse.se");
    let Shape::Ellipse { c: first, .. } = &d.shapes[0] else {
        panic!()
    };
    let Shape::Ellipse { c: second, .. } = &d.shapes[1] else {
        panic!()
    };
    let expected = *first + Point::new(0.75 * FRAC_1_SQRT_2, -0.5 * FRAC_1_SQRT_2);
    assert!(
        second.dist(expected) < 1e-9,
        "second center = {second:?}, expected = {expected:?}"
    );
}

#[test]
fn for_loop_repeats() {
    let d = draw("for i = 1 to 3 do { box }");
    assert_eq!(d.shapes.len(), 3);
}

#[test]
fn for_loop_budget_preflights_before_body_parse() {
    let pic = parse("for i = 1 to 3 do { bxo }").unwrap();
    let err = eval_with_limits(
        &pic,
        EvalLimits {
            max_loop_iterations: 2,
            ..Default::default()
        },
    )
    .unwrap_err();

    assert!(err.msg.contains("for loop exceeded 2 iterations"), "{err}");
    assert!(!err.msg.contains("expected an object"), "{err}");
}

#[test]
fn shape_budget_caps_loop_expansion() {
    let pic = parse("for i = 1 to 3 do { box }").unwrap();
    let err = eval_with_limits(
        &pic,
        EvalLimits {
            max_loop_iterations: 10,
            max_shapes: 2,
            ..Default::default()
        },
    )
    .unwrap_err();

    assert!(err.msg.contains("drawing exceeded 2 shapes"), "{err}");
}

#[test]
fn for_loop_can_assign_subscripted_counter() {
    // dpic oracle: the subscript is read once, when the loop starts, so
    // `a[1]` is the counter throughout even though the body moves `i`.
    let d = draw("i = 1\nfor a[i] = 1 to 3 do { i += 1 }\nprint i; print a[1]");
    assert_eq!(d.diagnostics, ["4", "4"]);
    assert!(crate::compile("i = 1\nfor a[i] = 1 to 3 do { i += 1 }\nprint a[2]").is_err());
}

#[test]
fn if_else_branches() {
    let d1 = draw("x = 1\nif x > 0 then { box } else { circle }");
    assert!(matches!(d1.shapes[0], Shape::Box { .. }));
    let d2 = draw("x = 0\nif x > 0 then { box } else { circle }");
    assert!(matches!(d2.shapes[0], Shape::Circle { .. }));
}

#[test]
fn define_macro_with_args() {
    let d = draw("define elem { box wid $1 }\nelem(0.5)\nelem(1.25)");
    assert_eq!(d.shapes.len(), 2);
    let Shape::Box { w: w0, .. } = &d.shapes[0] else {
        panic!()
    };
    let Shape::Box { w: w1, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!((*w0 - 0.5).abs() < 1e-9 && (*w1 - 1.25).abs() < 1e-9);
}

#[test]
fn define_accepts_arbitrary_delimiter() {
    let d = draw("define elem / box /\nelem");
    assert_eq!(d.shapes.len(), 1);
    assert!(matches!(d.shapes[0], Shape::Box { .. }));
}

#[test]
fn labelled_call_to_multiline_body_macro() {
    // A multi-line `{ … }` body picks up newlines after `{` / before `}`.
    // They must not leak into a labelled call (`Q: m()` -> `Q: ⏎ <obj>`),
    // which would be a parse error. The block's terminals must still resolve.
    let d = draw(
        "define elem {\n  [\n    box wid 0.4 ht 0.2\n    L: last box.w\n    R: last box.e\n  ]\n}\nQ: elem() with .L at (1,1)\n\"x\" at Q.R",
    );
    // the block drew its box, and Q.R (a block sub-label) resolved for the text
    assert!(d.shapes.iter().any(|s| matches!(s, Shape::Box { .. })));
    let Shape::Text { at, .. } = d.shapes.last().unwrap() else {
        panic!()
    };
    // Q placed with .L (west) at (1,1); .R (east) is one box-width to the right
    assert!(
        (at.x - 1.4).abs() < 1e-6 && (at.y - 1.0).abs() < 1e-6,
        "at = {at:?}"
    );
}

#[test]
fn copied_forward_macro_expands_in_deferred_multiline_call() {
    let dir = std::env::temp_dir().join(format!("rpic_forward_macro_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.pic"),
        "define outer { if gate then { inner(0.2,\n  0.3) } }\ndefine inner { box wid $1 ht $2 }\n",
    )
    .unwrap();

    let pic = parse_in_dir(
        "if 1 then { copy \"lib.pic\" }\ngate = 1\nouter()",
        Some(dir.as_path()),
    )
    .unwrap();
    let d = eval(&pic).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let Shape::Box { w, h, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 0.2).abs() < 1e-9 && (*h - 0.3).abs() < 1e-9);
}

#[test]
fn deferred_body_uses_macro_frame_from_own_expansion() {
    let d = draw(
        "define draw_one { [\n  scalev = 2\n  define project { $1/scalev }\n  if use_it then { box wid project(4) ht 0.1 }\n] }\ndefine draw_two { define project { $1/future_scale } }\nuse_it = 1\ndraw_one()\ndraw_two()",
    );
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 2.0).abs() < 1e-9, "w = {w}");
}

#[test]
fn subscripted_variables_store_by_index() {
    let d = draw("P[1] = 0.4\nP[2] = 0.9\nP[2] += 0.1\nbox wid P[2] ht P[1]");
    let Shape::Box { w, h, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 1.0).abs() < 1e-9 && (*h - 0.4).abs() < 1e-9);
}

#[test]
fn multidimensional_variables_store_by_index_tuple() {
    let d = draw("M[1,2] = 0.7\nj = 2\nM[1,j] += 0.2\nbox wid M[1,2] ht 0.3");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 0.9).abs() < 1e-9, "w = {w}");
}

#[test]
fn subscripted_label_places_resolve_by_index() {
    let d = draw("for i = 1 to 2 do { A[i]: circle rad 0.01 at (i,0) }\nline from A[1] to A[2]");
    let Shape::Path { pts, .. } = &d.shapes[2] else {
        panic!()
    };
    assert!(
        pts[0].dist(Point::new(1.0, 0.0)) < 1e-9,
        "start {:?}",
        pts[0]
    );
    assert!(pts[1].dist(Point::new(2.0, 0.0)) < 1e-9, "end {:?}", pts[1]);
}

#[test]
fn for_loop_places_in_a_row() {
    // boxes step right by default; bbox should be ~3*boxwid wide
    let d = draw("for i = 1 to 3 do { box; move }");
    assert!(d.bbox.width() > 2.0);
}

#[test]
fn animate_timing() {
    let d = draw(
        "A: box\narrow\nbox\nanimate A with \"fade\" for 0.5\nanimate last arrow with \"draw\"\nanimate 2nd box with \"pop\" after A",
    );
    assert_eq!(d.anims.len(), 3);
    // A: fade, start 0, dur 0.5, targets shape 0
    assert_eq!(d.anims[0].effect, "fade");
    assert_eq!(d.anims[0].shape, 0);
    assert!((d.anims[0].start).abs() < 1e-9 && (d.anims[0].duration - 0.5).abs() < 1e-9);
    // arrow: draw, sequential after A -> start 0.5, default dur 0.6, shape 1
    assert_eq!(d.anims[1].shape, 1);
    assert!((d.anims[1].start - 0.5).abs() < 1e-9);
    // 2nd box: pop, after A (ends at 0.5) -> start 0.5, shape 2
    assert_eq!(d.anims[2].shape, 2);
    assert!((d.anims[2].start - 0.5).abs() < 1e-9);
}

#[test]
fn animate_repeat_yoyo_ease() {
    let d = draw("box\nanimate last box with \"pop\" repeat 3 yoyo ease \"elastic.out(1, 0.3)\"");
    assert_eq!(d.anims.len(), 1);
    let a = &d.anims[0];
    assert_eq!(a.repeat, 3);
    assert!(a.yoyo);
    assert_eq!(a.ease.as_deref(), Some("elastic.out(1, 0.3)"));
    // No warning: yoyo is paired with a repeat.
    assert!(!d.warnings.iter().any(|w| w.kind == "yoyo_without_repeat"));
}

#[test]
fn animate_infinite_repeat_does_not_stall_sequence() {
    // An infinite loop must not push the next animation's start to infinity:
    // sequential timing tracks only the first iteration's end.
    let d = draw(
        "box\nbox\nanimate 1st box with \"fade\" for 0.4 repeat -1\nanimate 2nd box with \"pop\"",
    );
    assert_eq!(d.anims[0].repeat, -1);
    assert!((d.anims[1].start - 0.4).abs() < 1e-9);
}

#[test]
fn animate_yoyo_without_repeat_warns() {
    let d = draw("box\nanimate last box with \"fade\" yoyo");
    assert_eq!(d.anims[0].repeat, 0);
    assert!(d.anims[0].yoyo); // flag is still recorded, just inert in GSAP
    assert!(d.warnings.iter().any(|w| w.kind == "yoyo_without_repeat"));
}

#[test]
fn animate_defaults_leave_repeat_fields_inert() {
    let d = draw("box\nanimate last box with \"fade\"");
    let a = &d.anims[0];
    assert_eq!(a.repeat, 0);
    assert!(!a.yoyo);
    assert_eq!(a.ease, None);
    assert_eq!(a.path, None);
}

#[test]
fn animate_type_effect_records_unit() {
    // #328: `type` reveals a label unit-by-unit; default is by character.
    let d = draw("box \"hi\"\nanimate last with \"type\"");
    assert_eq!(d.anims[0].effect, "type");
    assert!(!d.anims[0].type_word);

    let d = draw("box \"one two\"\nanimate last with \"type\" by word");
    assert!(d.anims[0].type_word);

    // explicit `by char` is the default
    let d = draw("box \"hi\"\nanimate last with \"type\" by char");
    assert!(!d.anims[0].type_word);
}

#[test]
fn animate_by_without_type_warns_and_is_inert() {
    let d = draw("box \"hi\"\nanimate last with \"fade\" by word");
    assert!(!d.anims[0].type_word);
    assert!(d.warnings.iter().any(|w| w.kind == "by_without_type"));
}

#[test]
fn animate_scramble_effect_records_charset() {
    // #329: `scramble` decodes a label; `by "…"` is an optional custom charset.
    let d = draw("box \"SECRET\"\nanimate last with \"scramble\"");
    assert_eq!(d.anims[0].effect, "scramble");
    assert_eq!(d.anims[0].scramble_chars, None);

    let d = draw("box \"SECRET\"\nanimate last with \"scramble\" by \"01\"");
    assert_eq!(d.anims[0].scramble_chars.as_deref(), Some("01"));

    // `by "…"` on a non-scramble effect warns and stays inert
    let d = draw("box \"x\"\nanimate last with \"fade\" by \"01\"");
    assert_eq!(d.anims[0].scramble_chars, None);
    assert!(d.warnings.iter().any(|w| w.kind == "by_without_scramble"));
}

#[test]
fn draggable_records_interactions() {
    // #331: `draggable` marks an object for the host to make grabbable; it is
    // interaction metadata, not a timeline effect, and leaves the SVG untouched.
    let d = draw("box \"drag me\"\ndraggable last");
    assert_eq!(d.interactions.len(), 1);
    assert_eq!(d.interactions[0].shape, 0);
    assert!(!d.interactions[0].inertia);
    assert_eq!(d.interactions[0].bounds, None);
    assert_eq!(d.interactions[0].axis, None);
    assert!(d.anims.is_empty());

    let d = draw("B: box wid 3 ht 2\nN: circle at B.c\ndraggable N inertia bounds B x");
    let x = &d.interactions[0];
    assert_eq!(x.shape, 1);
    assert!(x.inertia);
    assert_eq!(x.bounds, Some(0));
    assert_eq!(x.axis, Some("x"));

    // `draggable` stays a usable variable name outside the directive position
    let d = draw("draggable = 3\nbox wid draggable ht 1");
    assert!(d.interactions.is_empty());
}

#[test]
fn animate_wiggle_effect_records_count() {
    // #330: `wiggle` shakes an object; `wiggles <n>` sets the oscillation count.
    let d = draw("box\nanimate last with \"wiggle\"");
    assert_eq!(d.anims[0].effect, "wiggle");
    assert_eq!(d.anims[0].wiggles, None);

    let d = draw("box\nanimate last with \"wiggle\" wiggles 6");
    assert_eq!(d.anims[0].wiggles, Some(6));

    // `wiggles` on a non-wiggle effect warns and stays inert; `wiggles` remains
    // a usable variable name outside an animate clause
    let d = draw("wiggles = 3\nbox\nanimate last with \"fade\" wiggles 4");
    assert_eq!(d.anims[0].wiggles, None);
    assert!(
        d.warnings
            .iter()
            .any(|w| w.kind == "wiggles_without_wiggle")
    );
}

#[test]
fn animate_draw_range_records_fractions() {
    // #343: `draw` gains an optional reveal window. A plain draw stays byte-inert
    // (no fractions recorded); `%` and bare fractions both land in [0,1].
    let d = draw("line right 2\nanimate last with \"draw\"");
    assert_eq!(d.anims[0].effect, "draw");
    assert_eq!(d.anims[0].draw_from, None);
    assert_eq!(d.anims[0].draw_to, None);

    let d = draw("line right 2\nanimate last with \"draw\" to 60%");
    assert_eq!(d.anims[0].draw_from, None);
    assert_eq!(d.anims[0].draw_to, Some(0.6));

    let d = draw("line right 2\nanimate last with \"draw\" from 40% to 60%");
    assert_eq!(d.anims[0].draw_from, Some(0.4));
    assert_eq!(d.anims[0].draw_to, Some(0.6));

    // a bare fraction means the same as the percent form
    let d = draw("line right 2\nanimate last with \"draw\" to 0.5");
    assert_eq!(d.anims[0].draw_to, Some(0.5));

    // out-of-range values clamp to [0,1]
    let d = draw("line right 2\nanimate last with \"draw\" from -10% to 250%");
    assert_eq!(d.anims[0].draw_from, Some(0.0));
    assert_eq!(d.anims[0].draw_to, Some(1.0));
}

#[test]
fn animate_rejects_invalid_timing_values() {
    for (src, want) in [
        (
            "box\nanimate last box with \"fade\" for -1",
            "animation duration must be non-negative",
        ),
        (
            "box\nanimate last box with \"fade\" at -0.1",
            "animation start time must be non-negative",
        ),
        (
            "box\nanimate last box with \"fade\" delay -0.1",
            "animation delay must be non-negative",
        ),
        (
            "B: [ box; box ]\nanimate B with \"fade\" stagger -0.1",
            "animation stagger must be non-negative",
        ),
        (
            "box\nanimate last box with \"fade\" for 1e100",
            "animation duration must be at most",
        ),
        (
            "box\nanimate last box with \"fade\" repeat 1e100",
            "animation repeat must be at most",
        ),
        (
            "box\nanimate last box with \"fade\" repeat -2",
            "animation repeat must be -1 or non-negative",
        ),
    ] {
        let err = eval(&parse(src).unwrap()).unwrap_err();
        assert!(err.msg.contains(want), "{src}: {err}");
    }
}

#[test]
fn animate_source_limits_can_only_lower_defaults() {
    let err = eval(&parse("maxrepeats = 2\nbox\nanimate last box with \"fade\" repeat 3").unwrap())
        .unwrap_err();
    assert!(err.msg.contains("animation repeat must be at most 2"));

    let err = eval(&parse("maxanimseconds = 0.5\nbox\nanimate last box with \"fade\"").unwrap())
        .unwrap_err();
    assert!(err.msg.contains("animation duration must be at most 0.5"));
}

#[test]
fn animate_source_limits_reset_to_host_defaults() {
    let d = draw(
        "maxanimrepeat = 2\nreset maxanimrepeat\nbox\nanimate last box with \"fade\" repeat 3",
    );
    assert_eq!(d.anims[0].repeat, 3);

    let d = draw("maxanimseconds = 0.5\nreset maxanimseconds\nbox\nanimate last box with \"fade\"");
    assert_eq!(d.anims[0].duration, DEFAULT_ANIM_DUR);
}

#[test]
fn animate_rejects_invalid_source_limits() {
    for (src, want) in [
        ("maxanimrepeat = -1", "maxanimrepeat must be non-negative"),
        ("maxanimseconds = -1", "maxanimseconds must be non-negative"),
    ] {
        let err = eval(&parse(src).unwrap()).unwrap_err();
        assert!(err.msg.contains(want), "{src}: {err}");
    }
}

#[test]
fn animate_move_records_the_path_shape() {
    // The dot (shape 1) travels along the line (shape 0).
    let d = draw("L: line right 3\nD: dot at L.start\nanimate D with \"move\" along L for 2");
    assert_eq!(d.anims.len(), 1);
    let a = &d.anims[0];
    assert_eq!(a.effect, "move");
    assert_eq!(a.shape, 1);
    assert_eq!(a.path, Some(0));
    assert!((a.duration - 2.0).abs() < 1e-9);
    // `move` is a known effect: no unknown-effect warning.
    assert!(
        !d.warnings
            .iter()
            .any(|w| w.kind == "unknown_animation_effect")
    );
}

#[test]
fn animate_move_without_path_errors() {
    let err = eval(&parse("box\nanimate last box with \"move\"").unwrap()).unwrap_err();
    assert!(err.msg.contains("`move` needs a path"));
}

#[test]
fn animate_along_without_move_warns_and_is_dropped() {
    let d = draw("L: line right 2\nbox\nanimate last box with \"fade\" along L");
    assert!(d.warnings.iter().any(|w| w.kind == "along_without_move"));
    // `along` is ignored for non-move effects — no path leaks into the manifest.
    assert_eq!(d.anims[0].path, None);
}

#[test]
fn animate_highlight_resolves_colour_forms() {
    // Named colour passes through; rgb()/0xRRGGBB resolve to hex.
    let d = draw(
        "box\nbox\nbox\nanimate 1st box with \"highlight\" to \"crimson\"\nanimate 2nd box with \"highlight\" to rgb(255,140,0)\nanimate 3rd box with \"highlight\" to 0x1b5e20",
    );
    assert_eq!(d.anims[0].color.as_deref(), Some("crimson"));
    assert_eq!(d.anims[1].color.as_deref(), Some("#ff8c00"));
    assert_eq!(d.anims[2].color.as_deref(), Some("#1b5e20"));
    assert!(
        !d.warnings
            .iter()
            .any(|w| w.kind == "unknown_animation_effect")
    );
}

#[test]
fn animate_highlight_without_colour_is_allowed() {
    let d = draw("box\nanimate last box with \"highlight\" repeat 1 yoyo");
    assert_eq!(d.anims[0].effect, "highlight");
    assert_eq!(d.anims[0].color, None);
}

#[test]
fn animate_to_without_highlight_warns_and_is_dropped() {
    let d = draw("box\nanimate last box with \"fade\" to \"red\"");
    assert!(d.warnings.iter().any(|w| w.kind == "to_without_highlight"));
    // `to` is ignored for non-highlight effects — no colour in the manifest.
    assert_eq!(d.anims[0].color, None);
}

#[test]
fn animate_stagger_fans_across_block_children() {
    let d = draw(
        "B: [ box \"a\"; box \"b\"; box \"c\" ]\nanimate B with \"fade\" for 0.3 stagger 0.15",
    );
    assert_eq!(d.anims.len(), 3);
    assert_eq!(d.anims[0].shape, 0);
    assert_eq!(d.anims[1].shape, 1);
    assert_eq!(d.anims[2].shape, 2);
    assert!((d.anims[0].start - 0.0).abs() < 1e-9);
    assert!((d.anims[1].start - 0.15).abs() < 1e-9);
    assert!((d.anims[2].start - 0.3).abs() < 1e-9);
    assert!(d.anims.iter().all(|a| a.effect == "fade"));
}

#[test]
fn animate_stagger_skips_invisible_spines() {
    // The explicit `move`s between boxes are invisible: only the 3 boxes
    // (s0, s2, s4) get stagger slots — s1/s3 are skipped.
    let d = draw("B: [ box; move; box; move; box ]\nanimate B with \"pop\" stagger 0.1");
    assert_eq!(d.anims.len(), 3);
    assert_eq!(
        d.anims.iter().map(|a| a.shape).collect::<Vec<_>>(),
        vec![0, 2, 4]
    );
}

#[test]
fn animate_stagger_advances_the_sequence_past_the_last_child() {
    let d = draw(
        "B: [ box; box ]\ncircle\nanimate B with \"pop\" for 0.2 stagger 0.1\nanimate last circle with \"fade\"",
    );
    // children at 0.0 and 0.1 (dur 0.2) → last ends at 0.1+0.2 = 0.3.
    assert!((d.anims[2].start - 0.3).abs() < 1e-9);
    assert_eq!(d.anims[2].effect, "fade");
}

#[test]
fn animate_after_a_staggered_block_with_invisible_spine() {
    // `after <block>` resolves to the block's own shape index; the stagger
    // path must record the whole-stagger end there, even when the block
    // leads with an invisible spine (a `move`) so the first *visible* child
    // isn't the block's shape (audit).
    let d = draw(
        "B: [ move right 0.1; box; box ]\ncircle\n\
             animate B with \"pop\" for 0.2 stagger 0.1\n\
             animate last circle with \"fade\" after B",
    );
    let c = d.anims.iter().find(|a| a.effect == "fade").unwrap();
    // last staggered child ends at 0.1 + 0.2 = 0.3, not the first child's 0.2
    assert!((c.start - 0.3).abs() < 1e-9, "{}", c.start);
}

#[test]
fn animate_stagger_without_block_warns_and_animates_single() {
    let d = draw("box\nanimate last box with \"fade\" stagger 0.1");
    assert!(d.warnings.iter().any(|w| w.kind == "stagger_without_block"));
    assert_eq!(d.anims.len(), 1);
    assert_eq!(d.anims[0].shape, 0);
}

#[test]
fn animate_morph_records_the_target_shape() {
    // Box A (shape 0) morphs into circle B (shape 1).
    let d = draw("A: box\nB: circle at A+(2,0)\nanimate A with \"morph\" into B for 1");
    assert_eq!(d.anims.len(), 1);
    assert_eq!(d.anims[0].effect, "morph");
    assert_eq!(d.anims[0].shape, 0);
    assert_eq!(d.anims[0].morph, Some(1));
    assert!(
        !d.warnings
            .iter()
            .any(|w| w.kind == "unknown_animation_effect")
    );
}

#[test]
fn animate_morph_without_target_errors() {
    let err = eval(&parse("box\nanimate last box with \"morph\"").unwrap()).unwrap_err();
    assert!(err.msg.contains("`morph` needs a target"));
}

#[test]
fn animate_into_without_morph_warns_and_is_dropped() {
    let d = draw("A: box\nB: circle at A+(2,0)\nanimate A with \"fade\" into B");
    assert!(d.warnings.iter().any(|w| w.kind == "into_without_morph"));
    assert_eq!(d.anims[0].morph, None);
}

#[test]
fn animate_scroll_sets_the_timeline_hint() {
    let d = draw("box\nanimate last box with \"fade\"\nanimate scroll");
    assert!(d.anim_scroll);
    // it is a directive, not an object animation
    assert_eq!(d.anims.len(), 1);
}

#[test]
fn animate_scroll_defaults_off() {
    let d = draw("box\nanimate last box with \"fade\"");
    assert!(!d.anim_scroll);
}

#[test]
fn animate_slide_records_direction() {
    let d = draw("box\nanimate last box with \"slide\" from left for 0.4");
    assert_eq!(d.anims[0].effect, "slide");
    assert_eq!(d.anims[0].from.as_deref(), Some("left"));
    assert!(!d.anims[0].out);
}

#[test]
fn animate_slide_without_direction_errors() {
    let err = eval(&parse("box\nanimate last box with \"slide\"").unwrap()).unwrap_err();
    assert!(err.msg.contains("`slide` needs a direction"));
}

#[test]
fn animate_from_without_slide_warns_and_is_dropped() {
    let d = draw("box\nanimate last box with \"fade\" from up");
    assert!(d.warnings.iter().any(|w| w.kind == "from_without_slide"));
    assert_eq!(d.anims[0].from, None);
}

#[test]
fn animate_out_is_a_modifier_on_any_effect() {
    let d = draw("box\nbox\nanimate 1st box with \"fade\" out\nanimate 2nd box with \"pop\"");
    assert!(d.anims[0].out);
    assert!(!d.anims[1].out); // default is an entrance
}

#[test]
fn animate_slide_and_out_compose() {
    let d = draw("box\nanimate last box with \"slide\" from down out");
    assert_eq!(d.anims[0].from.as_deref(), Some("down"));
    assert!(d.anims[0].out);
}

#[test]
fn behind_sets_render_layer_without_changing_shape_indices() {
    let d = draw("A: box\nB: box behind A\nanimate B with \"fade\"");
    assert_eq!(d.shapes.len(), 2);
    assert_eq!(d.shape_layers, vec![0, -1]);
    assert_eq!(d.anims.len(), 1);
    assert_eq!(d.anims[0].shape, 1);
}

#[test]
fn behind_keeps_last_and_ordinals_semantic() {
    let d = draw("A: box at (0,0)\nB: box behind A at (2,0)\nline from last box.c to 1st box.c");
    let Shape::Path { pts, .. } = &d.shapes[2] else {
        panic!()
    };
    assert_eq!(pts.len(), 2);
    assert!(
        pts[0].dist(Point::new(2.0, 0.0)) < 1e-9,
        "start = {:?}",
        pts[0]
    );
    assert!(
        pts[1].dist(Point::new(0.0, 0.0)) < 1e-9,
        "end = {:?}",
        pts[1]
    );
}

#[test]
fn continue_extends_previous_line() {
    // issue #7: `continue` appends a segment to the last line (no new shape)
    let d = draw("line right 1\ncontinue down 0.5");
    assert_eq!(d.shapes.len(), 1, "should extend, not add a shape");
    let Shape::Path { pts, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(pts.len(), 3);
    assert!(pts[2].dist(Point::new(1.0, -0.5)) < 1e-9, "{:?}", pts[2]);
    // bare continue extends in the current direction by linewid
    let d2 = draw("line right 1\ncontinue");
    let Shape::Path { pts, .. } = &d2.shapes[0] else {
        panic!()
    };
    assert!((pts.last().unwrap().x - 1.5).abs() < 1e-9);
}

#[test]
fn continue_rejects_closed_path() {
    let err =
        eval(&parse("line right then up then left close\ncontinue right").unwrap()).unwrap_err();
    assert!(err.msg.contains("polygon is closed"), "{err}");
}

#[test]
fn arc_from_to_endpoints_and_radius() {
    // issue #6: `arc from A to B` passes through both endpoints
    let d = draw("A:(0,0)\nB:(1,1)\narc from A to B");
    let Shape::Arc { c, r, a0, a1, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*r - 2.0_f64.sqrt() / 2.0).abs() < 1e-9, "r = {r}");
    let s = *c + Point::new(a0.cos(), a0.sin()) * *r;
    let e = *c + Point::new(a1.cos(), a1.sin()) * *r;
    assert!(s.dist(Point::new(0.0, 0.0)) < 1e-9, "start {s:?}");
    assert!(e.dist(Point::new(1.0, 1.0)) < 1e-9, "end {e:?}");

    let d_short = draw("arc from (0,0) to (0.3,0)");
    let Shape::Arc { r, .. } = &d_short.shapes[0] else {
        panic!()
    };
    assert!((*r - 0.25).abs() < 1e-9, "r = {r}");

    let d_custom = draw("arcrad = 0.5\narc from (0,0) to (0.3,0)");
    let Shape::Arc { r, .. } = &d_custom.shapes[0] else {
        panic!()
    };
    assert!((*r - 0.5).abs() < 1e-9, "r = {r}");

    // explicit radius is honored
    let d2 = draw("A:(0,0)\nB:(1,0)\narc from A to B rad 2");
    let Shape::Arc { r, .. } = &d2.shapes[0] else {
        panic!()
    };
    assert!((*r - 2.0).abs() < 1e-9, "r = {r}");
}

#[test]
fn arc_direction_disambiguates_from_to_radius() {
    let d = draw(
        "arc left from (0.5,0) to (0,0.5) rad 0.5\n\
             arc right from (0.5,0) to (0,0.5) rad 0.5 dashed",
    );
    let Shape::Arc {
        c: left,
        a0: left_a0,
        a1: left_a1,
        ..
    } = &d.shapes[0]
    else {
        panic!()
    };
    let Shape::Arc {
        c: right,
        a0: right_a0,
        a1: right_a1,
        ..
    } = &d.shapes[1]
    else {
        panic!()
    };

    assert!(left.dist(Point::new(0.0, 0.0)) < 1e-9, "left = {left:?}");
    assert!(right.dist(Point::new(0.5, 0.5)) < 1e-9, "right = {right:?}");
    assert!((left_a1 - left_a0).abs() < PI);
    assert!((right_a1 - right_a0).abs() > PI);
}

#[test]
fn arc_with_center_at_disambiguates_large_clockwise_sweep() {
    let d = draw("arc cw rad 1 from (0,-1) to (1,0) with .c at (0,0)");
    let Shape::Arc { c, r, a0, a1, .. } = &d.shapes[0] else {
        panic!()
    };
    let start = *c + Point::new(a0.cos(), a0.sin()) * *r;
    let end = *c + Point::new(a1.cos(), a1.sin()) * *r;

    assert!(c.dist(Point::ZERO) < 1e-9, "center = {c:?}");
    assert!((*r - 1.0).abs() < 1e-9, "r = {r}");
    assert!(
        start.dist(Point::new(0.0, -1.0)) < 1e-9,
        "start = {start:?}"
    );
    assert!(end.dist(Point::new(1.0, 0.0)) < 1e-9, "end = {end:?}");
    assert!(*a1 - *a0 < -PI, "sweep = {}", *a1 - *a0);
}

#[test]
fn arc_width_height_attrs_size_arrowheads() {
    let d = draw("arc <-> wid .5 ht .75");
    let Shape::Arc { style, .. } = &d.shapes[0] else {
        panic!()
    };

    assert!(
        (style.arrow_wid - 0.5).abs() < 1e-9,
        "wid = {}",
        style.arrow_wid
    );
    assert!(
        (style.arrow_ht - 0.75).abs() < 1e-9,
        "ht = {}",
        style.arrow_ht
    );
}

#[test]
fn scale_converts_user_units_to_inches() {
    // `scale = 2` means two user units per inch: defaults stay the same
    // physical size, while explicit dimensions and coordinates are halved.
    let d = draw("scale = 2\nbox");
    let Shape::Box { w, h, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(
        (*w - 0.75).abs() < 1e-9 && (*h - 0.5).abs() < 1e-9,
        "{w} x {h}"
    );

    let d = draw("scale = 2\nbox wid 2 ht 1");
    let Shape::Box { w, h, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 1.0).abs() < 1e-9 && (*h - 0.5).abs() < 1e-9);

    let d = draw("scale = 2\nline from (0,0) to (2,0)");
    let Shape::Path { pts, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((pts.last().unwrap().x - 1.0).abs() < 1e-9, "{pts:?}");

    let d = draw("scale = 2\nA: (2,0)\nbox wid A.x ht .2");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 1.0).abs() < 1e-9, "w = {w}");

    let d = draw("scale = 2\nbox wid 2 ht 1\nscale = 1\nbox wid 1 ht .5");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 2.0).abs() < 1e-9, "w = {w}");
    let Shape::Box { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!((c.x - 2.5).abs() < 1e-9, "center = {c:?}");
}

#[test]
fn same_reuses_previous_dims() {
    // issue #4: `box same` reuses the previous box's dimensions
    let d = draw("box wid 1 ht 0.4 at 0,0\nbox same at 2,0");
    let Shape::Box { w, h, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!(
        (*w - 1.0).abs() < 1e-9 && (*h - 0.4).abs() < 1e-9,
        "{w} x {h}"
    );
}

#[test]
fn same_reuses_previous_open_vector() {
    let d = draw("line up 1\nright\nline same");
    let Shape::Path { pts, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!(pts[0].dist(Point::new(0.0, 1.0)) < 1e-9, "{pts:?}");
    assert!(pts[1].dist(Point::new(0.0, 2.0)) < 1e-9, "{pts:?}");
}

#[test]
fn spline_expr_is_tension_not_distance() {
    // issue #63: `spline <expr>` is a dpic tension parameter, not a bare
    // distance. The control polygon (and thus start/end) must be unchanged,
    // and the tension recorded.
    let d = draw("spline 0.5 from 0,0 to 1,1 to 2,0");
    let Shape::Spline { pts, tension, .. } = &d.shapes[0] else {
        panic!("expected a spline")
    };
    assert_eq!(*tension, Some(0.5));
    assert_eq!(pts.len(), 3, "tension must not add a segment: {pts:?}");
    assert!(pts[0].dist(Point::new(0.0, 0.0)) < 1e-9, "{pts:?}");
    assert!(pts[2].dist(Point::new(2.0, 0.0)) < 1e-9, "{pts:?}");
}

#[test]
fn spline_variable_tension_does_not_drift() {
    // The doc/spline.pic idiom: `for x … { spline x from 0,0 … }`. Each
    // tensioned spline must keep the same start/end as the untensioned one
    // (only the curvature changes), instead of `x` shifting the geometry.
    let plain = draw("spline from 0,0 up 1.5 then right 2 then down 1.5");
    let Shape::Spline {
        pts: p0,
        tension: t0,
        ..
    } = &plain.shapes[0]
    else {
        panic!()
    };
    assert_eq!(*t0, None);

    let tensioned = draw("x = 0.6\nspline x from 0,0 up 1.5 then right 2 then down 1.5");
    let Shape::Spline {
        pts: p1,
        tension: t1,
        ..
    } = &tensioned.shapes[0]
    else {
        panic!()
    };
    assert_eq!(*t1, Some(0.6));
    assert_eq!(p0.len(), p1.len());
    assert!(p0.first().unwrap().dist(*p1.first().unwrap()) < 1e-9);
    assert!(p0.last().unwrap().dist(*p1.last().unwrap()) < 1e-9);
}

#[test]
fn chop_trims_line_endpoints() {
    // issue #4: `chop` trims circlerad (0.25) off each end
    let d = draw("circle at 0,0\ncircle at 2,0\nline from 1st circle to 2nd circle chop");
    let Shape::Path { pts, .. } = &d.shapes[2] else {
        panic!()
    };
    assert!((pts[0].x - 0.25).abs() < 1e-9, "start {:?}", pts[0]);
    assert!(
        (pts.last().unwrap().x - 1.75).abs() < 1e-9,
        "end {:?}",
        pts.last()
    );

    let d = draw("line from (0,0) to (2,0) chop 0 chop .5");
    let Shape::Path { pts, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((pts[0].x - 0.0).abs() < 1e-9, "{pts:?}");
    assert!((pts[1].x - 1.5).abs() < 1e-9, "{pts:?}");

    let d = draw("line from (0,0) to (2,0) chop .5 chop 0");
    let Shape::Path { pts, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((pts[0].x - 0.5).abs() < 1e-9, "{pts:?}");
    assert!((pts[1].x - 2.0).abs() < 1e-9, "{pts:?}");

    let d = draw("line from (0,0) to (2,0) chop -.25 chop -.5");
    let Shape::Path { pts, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((pts[0].x + 0.25).abs() < 1e-9, "{pts:?}");
    assert!((pts[1].x - 2.5).abs() < 1e-9, "{pts:?}");
}

#[test]
fn chop_on_zero_length_line_is_ignored_like_dpic() {
    let plain = draw("line from (0,0) to (0,0)");
    let chopped = draw("line from (0,0) to (0,0) chop -0.1");
    assert_eq!(crate::to_svg(&chopped), crate::to_svg(&plain));

    let Shape::Path { pts, .. } = &chopped.shapes[0] else {
        panic!()
    };
    assert_eq!(pts, &[Point::ZERO, Point::ZERO]);
    assert!(pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()));

    let extended = draw("line from (0,0) to (1,0) chop -0.1");
    let Shape::Path { pts, .. } = &extended.shapes[0] else {
        panic!()
    };
    assert!((pts[0].x + 0.1).abs() < 1e-9, "{pts:?}");
    assert!((pts[1].x - 1.1).abs() < 1e-9, "{pts:?}");
}

#[test]
fn unknown_variables_are_errors() {
    assert!(eval(&parse("box wid typo ht 0.2").unwrap()).is_err());
    assert!(eval(&parse("typo += 1").unwrap()).is_err());
}

#[test]
fn rand_advances_and_seed_repeats() {
    let mut st = State::new();
    let a = st.eval_expr(&Expr::Rand(None)).unwrap();
    let b = st.eval_expr(&Expr::Rand(None)).unwrap();
    assert!((0.0..1.0).contains(&a));
    assert!((0.0..1.0).contains(&b));
    assert_ne!(a, b);

    let seeded_a = st
        .eval_expr(&Expr::Rand(Some(Box::new(Expr::Num(1.0)))))
        .unwrap();
    let seeded_b = st
        .eval_expr(&Expr::Rand(Some(Box::new(Expr::Num(1.0)))))
        .unwrap();
    assert_eq!(seeded_a, seeded_b);
    assert!((seeded_a - 0.840_187_717).abs() < 1e-9, "{seeded_a}");
    let next = st.eval_expr(&Expr::Rand(None)).unwrap();
    assert!((next - 0.394_382_927).abs() < 1e-9, "{next}");
}

#[test]
fn arithmetic_matches_dpic_edge_cases() {
    assert_eq!(scalar("5.5 % 2").unwrap(), 0.0);
    assert_eq!(scalar("2.5 % 2").unwrap(), 1.0);
    assert_eq!(scalar("-2.5 % 2").unwrap(), -1.0);
    assert!(scalar("5 % 0.4").is_err());

    let mut st = State::new();
    st.eval_stmts(&parse("x = 5.5; x %= 2").unwrap().stmts)
        .unwrap();
    assert_eq!(st.vars["x"], 0.0);

    assert_eq!(scalar("sign(0)").unwrap(), 1.0);
    assert_eq!(scalar("sign(-0.1)").unwrap(), -1.0);

    assert_eq!(scalar("(-2)^3").unwrap(), -8.0);
    assert_eq!(scalar("(-2)^2").unwrap(), 4.0);
    assert_eq!(scalar("0^0").unwrap(), 1.0);
    assert!(scalar("(-2)^0.5").is_err());
    assert!(scalar("0^-1").is_err());
}

#[test]
fn long_allowed_binary_chain_evaluates_left_to_right() {
    let expr = (0..120).map(|_| "1").collect::<Vec<_>>().join("+");
    assert_eq!(scalar(&expr).unwrap(), 120.0);

    let mut st = State::new();
    st.eval_stmts(
        &parse("x = 0\ny = (x = x + 1) + (x = x + 10) + (x = x + 100)")
            .unwrap()
            .stmts,
    )
    .unwrap();
    assert_eq!(st.vars["x"], 111.0);
    assert_eq!(st.vars["y"], 123.0);
}

#[test]
fn standalone_text_occupies_invisible_box() {
    let d = draw("textwid = 1; textht = .2\n\"x\"\nbox wid .2 ht .2");
    let Shape::Text { at, .. } = &d.shapes[0] else {
        panic!()
    };
    // dpic oracle: the text is centred on the current position, and the
    // position then moves on by half its width
    assert!(at.x.abs() < 1e-9, "text at {at:?}");
    let Shape::Box { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!((c.x - 0.6).abs() < 1e-9, "box center {c:?}");
}

#[test]
fn text_position_modifies_the_preceding_string_only() {
    let d = draw("\"LLLL\" ljust");
    let Shape::Text { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].halign, -1);

    let d = draw("\"RRRR\" rjust");
    let Shape::Text { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].halign, 1);

    let d = draw("box wid 1 ht .6 \"AAAA\" above \"BBBB\" below");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].valign, 1);
    assert_eq!(text[1].valign, -1);

    let d = draw("box \"AAAA\" above \"BBBB\"");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].valign, 1);
    assert_eq!(text[1].valign, 0);
}

#[test]
fn fit_sizes_closed_objects_to_preceding_text() {
    let d = draw(
        "box \"wide label\" fit\n\
             ellipse \"one\" \"two\" \"three\" fit\n\
             circle \"wide label\" fit",
    );

    let Shape::Box { w, h, text, .. } = &d.shapes[0] else {
        panic!()
    };
    let (want_w, want_h) = fitted_text_size(text).unwrap();
    assert!((*w - want_w).abs() < 1e-9, "box w = {w}, want {want_w}");
    assert!((*h - want_h).abs() < 1e-9, "box h = {h}, want {want_h}");

    let Shape::Ellipse { w, h, text, .. } = &d.shapes[1] else {
        panic!()
    };
    let (want_w, want_h) = fitted_text_size(text).unwrap();
    assert!((*w - want_w).abs() < 1e-9, "ellipse w = {w}, want {want_w}");
    assert!((*h - want_h).abs() < 1e-9, "ellipse h = {h}, want {want_h}");

    let Shape::Circle { r, text, .. } = &d.shapes[2] else {
        panic!()
    };
    let (want_w, want_h) = fitted_text_size(text).unwrap();
    let want_r = want_w.hypot(want_h) / 2.0;
    assert!((*r - want_r).abs() < 1e-9, "circle r = {r}, want {want_r}");
}

#[test]
fn fit_respects_explicit_dimensions_and_text_order() {
    let d = draw("box wid 1 ht .2 \"very long label\" fit");
    assert_box_size(&d.shapes[0], 1.0, 0.2);

    let before = draw("box \"short\" fit");
    let after = draw("box \"short\" fit \"this later text does not affect fit\"");
    let Shape::Box {
        w: before_w,
        h: before_h,
        ..
    } = &before.shapes[0]
    else {
        panic!()
    };
    let Shape::Box {
        w: after_w,
        h: after_h,
        ..
    } = &after.shapes[0]
    else {
        panic!()
    };
    assert!((*before_w - *after_w).abs() < 1e-9);
    assert!((*before_h - *after_h).abs() < 1e-9);
}

#[test]
fn fit_without_preceding_visible_text_errors() {
    let err = eval(&parse("box fit").unwrap()).unwrap_err();
    assert!(err.msg.contains("visible text"), "{}", err.msg);

    let err = eval(&parse("box \"\" fit").unwrap()).unwrap_err();
    assert!(err.msg.contains("visible text"), "{}", err.msg);
}

#[test]
fn brace_draws_curly_annotation_between_points() {
    let d = draw("brace from (0,0) to (2,0) down \"n\" wid .25 bracepos .25");
    let Shape::Brace {
        a,
        b,
        cubics,
        label_at,
        text,
        ..
    } = &d.shapes[0]
    else {
        panic!()
    };
    assert!(a.dist(Point::new(0.0, 0.0)) < 1e-9, "a = {a:?}");
    assert!(b.dist(Point::new(2.0, 0.0)) < 1e-9, "b = {b:?}");
    assert_eq!(text[0].s, "n");
    assert!(label_at.y < -0.25, "label_at = {label_at:?}");
    assert!(
        (cubics[2][3].x - 0.5).abs() < 1e-9,
        "cusp = {:?}",
        cubics[2][3]
    );
    assert!(cubics[2][3].y < -0.2, "cusp = {:?}", cubics[2][3]);
    assert!(d.bbox.min.y < -0.25, "bbox = {:?}", d.bbox);
}

#[test]
fn brace_side_words_choose_absolute_side() {
    let up = draw("brace from (0,0) to (2,0) up wid .2");
    let down = draw("brace from (0,0) to (2,0) down wid .2");
    let Shape::Brace {
        label_at: up_label, ..
    } = &up.shapes[0]
    else {
        panic!()
    };
    let Shape::Brace {
        label_at: down_label,
        ..
    } = &down.shapes[0]
    else {
        panic!()
    };
    assert!(up_label.y > 0.0, "up label = {up_label:?}");
    assert!(down_label.y < 0.0, "down label = {down_label:?}");
}

#[test]
fn brace_labeloffset_moves_label_outward_from_cusp() {
    let base = draw("brace from (0,0) to (2,0) up \"n\" wid .25");
    let far = draw("brace from (0,0) to (2,0) up \"n\" wid .25 labeloffset .2");
    let Shape::Brace {
        label_at: base_label,
        ..
    } = &base.shapes[0]
    else {
        panic!()
    };
    let Shape::Brace {
        label_at: far_label,
        ..
    } = &far.shapes[0]
    else {
        panic!()
    };
    assert!(
        (far_label.y - base_label.y - 0.2).abs() < 1e-9,
        "base = {base_label:?}, far = {far_label:?}"
    );
}

#[test]
fn brace_compass_anchors_use_curve_bbox() {
    let d = draw(
        "B: brace from (0,0) to (2,0) up wid .25 bracepos .25\n\
             circle rad .01 at B.nw\n\
             circle rad .01 at B.ne\n\
             circle rad .01 at B.n\n\
             circle rad .01 at B.c",
    );
    let circles: Vec<Point> = d
        .shapes
        .iter()
        .skip(1)
        .map(|shape| {
            let Shape::Circle { c, .. } = shape else {
                panic!()
            };
            *c
        })
        .collect();

    assert!(circles[0].x.abs() < 1e-9, "nw = {:?}", circles[0]);
    assert!((circles[1].x - 2.0).abs() < 1e-9, "ne = {:?}", circles[1]);
    assert!(
        (circles[0].y - circles[1].y).abs() < 1e-9,
        "nw = {:?}, ne = {:?}",
        circles[0],
        circles[1]
    );
    assert!(
        (circles[2].x - 1.0).abs() < 1e-9 && circles[2].y > 0.2,
        "n = {:?}",
        circles[2]
    );
    assert!(
        (circles[3].x - 0.5).abs() < 1e-9 && circles[3].y > 0.2,
        "c = {:?}",
        circles[3]
    );
}

#[test]
fn brace_has_open_object_anchors_and_length() {
    let d = draw(
        "B: brace from (0,0) to (2,0) down wid .25\n\
             box wid (B.len) ht .1 at B.c\n\
             line from B.start to B.end",
    );
    assert_box_size(&d.shapes[1], 2.0, 0.1);
    let Shape::Path { pts, .. } = &d.shapes[2] else {
        panic!()
    };
    assert!(pts[0].dist(Point::new(0.0, 0.0)) < 1e-9);
    assert!(pts[1].dist(Point::new(2.0, 0.0)) < 1e-9);
}

#[test]
fn bracepos_must_be_inside_segment() {
    let err = eval(&parse("brace from (0,0) to (1,0) bracepos 1").unwrap()).unwrap_err();
    assert!(err.msg.contains("bracepos"), "{}", err.msg);
}

#[test]
fn style_globals_and_dash_lengths_apply() {
    let d = draw("linethick = 3\nline dashed .2\nline dotted .05");
    let Shape::Path { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.thick, Some(3.0));
    assert_eq!(style.dash, Dash::Dashed(0.2));
    let Shape::Path { style, .. } = &d.shapes[1] else {
        panic!()
    };
    assert_eq!(style.dash, Dash::Dotted(Some(0.05)));
}

#[test]
fn hatch_style_records_pattern_attributes() {
    let d = draw("box crosshatch hatchangle 30 hatchsep .05 hatchwidth 1.5 hatchcolor red");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    let hatch = style.hatch.as_ref().expect("expected hatch style");
    assert!(hatch.cross);
    assert!((hatch.angle - 30.0).abs() < 1e-9);
    assert!((hatch.sep - 0.05).abs() < 1e-9);
    assert!((hatch.width - 1.5).abs() < 1e-9);
    assert_eq!(hatch.color, "red");
    assert!(style.fill_open);
}

#[test]
fn opacity_style_records_fill_opacity() {
    let d = draw("box fill .8 opacity .4");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill_opacity, Some(0.4));
}

#[test]
fn block_opacity_multiplies_child_fill_opacity() {
    let d = draw("[ box opacity .5; circle ] opacity .5");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill_opacity, Some(0.25));
    let Shape::Circle { style, .. } = &d.shapes[1] else {
        panic!()
    };
    assert_eq!(style.fill_opacity, Some(0.5));
}

#[test]
fn opacity_must_be_between_zero_and_one() {
    let err = eval(&parse("box opacity 1.1").unwrap()).unwrap_err();
    assert!(err.msg.contains("opacity"), "{}", err.msg);
    let err = eval(&parse("box opacity -0.1").unwrap()).unwrap_err();
    assert!(err.msg.contains("opacity"), "{}", err.msg);
}

#[test]
fn standalone_text_rejects_opacity() {
    let err = eval(&parse("\"note\" opacity .5").unwrap()).unwrap_err();
    assert!(err.msg.contains("filled regions"), "{}", err.msg);
}

#[test]
fn color_attribute_expands_runtime_macro_string() {
    let d = draw(
        "r = 0; g = 0; b = 0.6\n\
             if dpicopt == optSVG then {\n\
               define customcolor { sprintf(\"rgb(%g,%g,%g)\", int(r*255), int(g*255), int(b*255)) }\n\
             }\n\
             arc color customcolor",
    );
    let Shape::Arc { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.stroke.as_deref(), Some("rgb(0,0,153)"));
    assert_eq!(style.fill, Some(Fill::Color("rgb(0,0,153)".into())));
}

#[test]
fn color_attribute_accepts_dpictools_rgbstring_macro_call() {
    let d = draw(
        "if dpicopt == optSVG then {\n\
               define rgbstring { sprintf(\"rgb(%g,%g,%g)\", int(($1)*255+0.5), int(($2)*255+0.5), int(($3)*255+0.5)) }\n\
             }\n\
             circle shaded rgbstring(1,0.84,0) outlined \"black\"",
    );
    let Shape::Circle { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("rgb(255,214,0)".into())));
    assert_eq!(style.stroke.as_deref(), Some("black"));
}

#[test]
fn ps_width_scales_drawing() {
    // issue #4, dpic oracle: `.PS 6` scales the painted picture, so the
    // box geometry is slightly under 6in once default stroke is reserved.
    let d = draw(".PS 6\nbox\n.PE");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 5.912_408_759).abs() < 1e-9, "w = {w}");
    assert!(
        (d.bbox.width() - 5.923_519_870).abs() < 1e-9,
        "w = {}",
        d.bbox.width()
    );
}

#[test]
fn text_extent_in_bbox() {
    // issue #5: a bare label must yield a non-degenerate bbox (no clipping)
    let d = draw("\"a long label here\"");
    assert!(d.bbox.width() > 0.5, "w = {}", d.bbox.width());
    assert!(d.bbox.height() > 0.1, "h = {}", d.bbox.height());
    // text wider than its box widens the bbox beyond the box
    let d2 = draw("box wid 0.2 ht 0.2 \"a very wide label\"");
    assert!(d2.bbox.width() > 0.3, "w = {}", d2.bbox.width());
}

#[test]
fn text_object_width_bounds_rendered_bbox() {
    // dpic oracle: a standalone text object's `wid` controls its bbox;
    // the literal text width is not used when an explicit width is given.
    let d = draw("\"abcdefghij\" wid 0.1");
    assert!(
        (d.bbox.width() - 0.1).abs() < 1e-9,
        "w = {}",
        d.bbox.width()
    );

    let d = draw(".PS 1\n\"abcdefghij\" wid 0.1\n.PE");
    assert!(
        (d.bbox.width() - 1.0).abs() < 1e-9,
        "w = {}",
        d.bbox.width()
    );
}

#[test]
fn text_position_and_offset_expand_bbox_in_the_rendered_direction() {
    let d = draw("textoffset = 0.1\n\"abc\" ljust at (0,0)");
    assert!(d.bbox.min.x >= 0.1 - 1e-9, "{:?}", d.bbox);

    let d = draw("textoffset = 0.1\n\"abc\" rjust at (0,0)");
    assert!(d.bbox.max.x <= -0.1 + 1e-9, "{:?}", d.bbox);

    let d = draw("textoffset = 0.1\n\"abc\" above at (0,0)");
    assert!(d.bbox.min.y > 0.0, "{:?}", d.bbox);

    let d = draw("textoffset = 0.1\n\"abc\" below at (0,0)");
    assert!(d.bbox.max.y < 0.0, "{:?}", d.bbox);
}

#[test]
fn invisible_geometry_is_on_the_page() {
    // dpic: the page is the box around everything placed, seen or not
    let wh = |src: &str| {
        let d = draw(src);
        (d.bbox.width(), d.bbox.height())
    };
    let close = |got: (f64, f64), want: (f64, f64)| {
        assert!(
            (got.0 - want.0).abs() < 1e-9 && (got.1 - want.1).abs() < 1e-9,
            "{got:?} != {want:?}"
        );
    };
    close(
        wh("box invis wid 4 ht 3 at (0,0)\nbox wid 1 ht 1 at (0,0)"),
        (4.0, 3.0),
    );
    close(
        wh("circle invis rad 2 at (0,0)\nbox wid 1 ht 1 at (0,0)"),
        (4.0, 4.0),
    );
    close(
        wh("ellipse invis wid 4 ht 3 at (0,0)\nbox wid 1 ht 1 at (0,0)"),
        (4.0, 3.0),
    );
    let pad = DEFAULT_STROKE_IN / 2.0;
    close(
        wh("line invis from (0,0) to (4,3)\nbox wid 1 ht 1 with .sw at (0,0)"),
        (4.0 + pad, 3.0 + pad),
    );
    // a block's declared size reserves its room, as a `move` does
    close(wh("[box wid 1 ht 1] wid 4 ht 3"), (4.0, 3.0));
    close(wh("[] wid 4 ht 3"), (4.0, 3.0));
    // … and never takes room from what the block draws
    close(
        wh("[box wid 2 ht 2] wid 0.5 ht 0.5"),
        (2.0 + DEFAULT_STROKE_IN, 2.0 + DEFAULT_STROKE_IN),
    );

    let d3 = draw("I: box invis wid 4 ht 4 at (0,0)\nbox wid 1 ht 1 with .sw at I.ne");
    let Shape::Box { c, .. } = &d3.shapes[1] else {
        panic!()
    };
    assert!(c.dist(Point::new(2.5, 2.5)) < 1e-9, "c = {c:?}");
}

#[test]
fn move_expands_drawing_bbox_like_dpic() {
    let d = draw("line from (0,0) to (1,0)\nmove left 0.4 from (0,0)");
    assert!(
        (d.bbox.width() - (1.4 + DEFAULT_STROKE_IN / 2.0)).abs() < 1e-9,
        "w = {}",
        d.bbox.width()
    );
}

#[test]
fn division_by_zero_errors() {
    // a zero divisor must error rather than silently produce NaN coordinates
    assert!(eval(&parse("box wid 1/0").unwrap()).is_err());
    assert!(eval(&parse("A:(0,0)\nB:(0,0)\nx = (B.x-A.x)/(B.y-A.y)").unwrap()).is_err());
}

#[test]
fn non_finite_numeric_values_error() {
    let literal = parse("box wid 1e999 ht 1").unwrap_err();
    assert!(literal.msg.contains("not finite"), "{literal}");

    for src in [
        "box wid exp(1000) ht 1",
        "box wid sqrt(-1) ht 1",
        "scale = exp(1000)\nbox",
        "x = 1e308\nx *= 1e308\nbox wid x",
    ] {
        let err = eval(&parse(src).unwrap()).unwrap_err();
        assert!(err.msg.contains("non-finite"), "{src}: {err}");
    }
}

#[test]
fn place_dot_in_coordinate_pair() {
    // (A.x, A.y - 1) — place scalar accessors inside a coordinate pair (issue #3)
    let d = draw("A: box wid 1 ht 1 at 2,3\nbox wid 0.2 ht 0.2 at (A.x, A.y - 1)");
    let Shape::Box { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!(
        (c.x - 2.0).abs() < 1e-9 && (c.y - 2.0).abs() < 1e-9,
        "c = {c:?}"
    );
}

#[test]
fn bare_coordinate_pair_places_label() {
    let d = draw("P: 1,2\nbox wid 0.2 ht 0.2 at P");
    let Shape::Box { c, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(c.dist(Point::new(1.0, 2.0)) < 1e-9, "c = {c:?}");
}

#[test]
fn block_sub_labels_resolve() {
    // `B.A` and `B.A.corner` reach a labelled object inside a block
    let d = draw("B: [ A: box wid 1 ht 1 at 0,0 ]\nbox wid 0.2 ht 0.2 with .sw at B.A.ne");
    let Shape::Box { c, .. } = &d.shapes.last().unwrap() else {
        panic!()
    };
    // the block is placed with its center at (0.5,0); inner A.ne is then
    // (1.0,0.5), and the small box centers 0.1 beyond that corner.
    assert!(
        (c.x - 1.1).abs() < 1e-9 && (c.y - 0.6).abs() < 1e-9,
        "c = {c:?}"
    );
}

#[test]
fn block_can_anchor_on_own_member() {
    // The block bbox center is not A.c, so this catches the two-pass anchor
    // resolution rather than accidentally aligning the block center.
    let d = draw("P:(2,3)\n[ A: box wid 1 ht 1 at 0,0; circle rad 0.1 at 2,0 ] with .A.c at P");
    let Shape::Box { c, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(c.dist(Point::new(2.0, 3.0)) < 1e-9, "A center = {c:?}");
    let Shape::Circle { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!(c.dist(Point::new(4.0, 3.0)) < 1e-9, "circle center = {c:?}");
}

#[test]
fn block_pair_anchor_uses_local_coordinates() {
    // dpic oracle: for `[ ... ] with (x,y) at P`, `(x,y)` is a point in
    // the block's local coordinate system, not an offset from its center.
    let d = draw("[ box wid 2 ht 1 at (1,0) ] with (0,0) at (10,20)");
    let Shape::Box { c, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(c.dist(Point::new(11.0, 20.0)) < 1e-9, "c = {c:?}");
}

#[test]
fn block_layout_matches_dpic_for_negative_box_width() {
    let d = draw("move 1\n[ box wid -0.5 ht 0.5 ]; box wid 0.75 ht 0.75");
    let boxes: Vec<Point> = d
        .shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Box { c, .. } => Some(*c),
            _ => None,
        })
        .collect();
    assert_eq!(boxes.len(), 2);
    assert!(
        boxes[0].dist(Point::new(0.75, 0.0)) < 1e-9,
        "negative box center = {:?}",
        boxes[0]
    );
    assert!(
        boxes[1].dist(Point::new(1.375, 0.0)) < 1e-9,
        "following box center = {:?}",
        boxes[1]
    );
}

#[test]
fn block_object_renders_attached_text() {
    let d = draw("[ box ] \"block label\"");
    assert!(d.shapes.iter().any(|s| {
        matches!(
            s,
            Shape::Text { text, .. } if text.iter().any(|line| line.s == "block label")
        )
    }));
}

#[test]
fn block_anchors_ignore_attached_text_extents() {
    // dpic oracle: text contributes to the painted bbox, but not to block
    // anchors such as `last [].s`; those come from the geometric objects.
    let d = draw(
        r#"B: [ right; box "{\bf veryveryverywide}"; move; box ]
box wid 0.1 ht 0.1 at B.s"#,
    );
    let Shape::Box { c, .. } = d.shapes.last().unwrap() else {
        panic!()
    };
    assert!(c.dist(Point::new(1.0, -0.25)) < 1e-9, "c = {c:?}");
}

#[test]
fn nested_macro_block_can_reference_parent_label() {
    let d = draw(
        "define marker { [ P: circle rad 0.01 at $1.start ] with .P at $1.start }\n[ A: arrow from (0,0) to (1,0); marker(A) ]",
    );
    let Shape::Path { pts, .. } = &d.shapes[0] else {
        panic!()
    };
    let Shape::Circle { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!(
        c.dist(pts[0]) < 1e-9,
        "circle = {c:?}, arrow start = {:?}",
        pts[0]
    );
}

#[test]
fn inline_blocks_carry_their_own_span() {
    let d = draw("box\nB: [\n  box\n  circle\n]\n[ ellipse ]");
    assert_eq!(d.blocks.len(), 2);
    let s0 = d.blocks[0].span.as_ref().unwrap();
    assert_eq!((s0.line, s0.col, s0.file.as_deref()), (2, 4, None));
    let s1 = d.blocks[1].span.as_ref().unwrap();
    assert_eq!((s1.line, s1.col), (6, 1));
    assert!(d.blocks.iter().all(|b| b.call.is_none()));
}

#[test]
fn macro_blocks_are_attributed_to_the_outermost_call() {
    let src = "define cell { [ box \"$1\" ] }\n\
               define pair { [ cell($1); cell($2) ] }\n\
               \n\
               X: pair(a, \"b c\")\n\
               cell(1.50)";
    let d = draw(src);
    // inner blocks come before their enclosing block
    assert_eq!(d.blocks.len(), 4);
    let outer = d
        .blocks
        .iter()
        .position(|b| b.label.as_deref() == Some("X"))
        .unwrap();
    // pair's own block and both nested cell blocks name the user's call on
    // line 4 — not the define bodies on lines 1-2, where the shapes point
    for b in &d.blocks[..3] {
        let s = b.span.as_ref().unwrap();
        assert_eq!((s.line, s.col, s.end_col), (4, 4, 18), "{b:?}");
        let call = b.call.as_ref().unwrap();
        assert_eq!(call.name, "pair");
        assert_eq!(call.args, ["a", "\"b c\""]);
    }
    assert_eq!(outer, 2);
    assert_eq!(d.blocks[0].parent, Some(outer));
    let first = d.blocks[0].shapes.0;
    assert_eq!(d.shape_spans[first].as_ref().unwrap().line, 1);
    // a direct top-level call
    let last = &d.blocks[3];
    let s = last.span.as_ref().unwrap();
    assert_eq!((s.line, s.col, s.end_col), (5, 1, 11));
    let call = last.call.as_ref().unwrap();
    assert_eq!(
        (call.name.as_str(), call.args.as_slice()),
        ("cell", &["1.5".to_string()][..])
    );
}

#[test]
fn macro_call_provenance_survives_deferred_bodies() {
    // calls inside a user `for` body are expanded at eval time; a block made
    // by a call nested in an `if` inside a macro still names the outer call
    let src = "define cell { [ box ] }\n\
               define maybe { if $1 > 0 then { cell } }\n\
               for i = 1 to 2 do { cell }\n\
               maybe(1)";
    let d = draw(src);
    assert_eq!(d.blocks.len(), 3);
    let lines: Vec<(u32, &str)> = d
        .blocks
        .iter()
        .map(|b| {
            (
                b.span.as_ref().unwrap().line,
                b.call.as_ref().unwrap().name.as_str(),
            )
        })
        .collect();
    assert_eq!(lines, [(3, "cell"), (3, "cell"), (4, "maybe")]);
    // a call without parentheses spans just the name
    let s = d.blocks[0].span.as_ref().unwrap();
    assert_eq!((s.col, s.end_col), (21, 25));
}

#[test]
fn position_vector_arithmetic() {
    // (w,h)/2 and p + q with correct precedence
    let d = draw("box wid 0.2 ht 0.2 at (2,4)/2 + (1,0)");
    let Shape::Box { c, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(
        (c.x - 2.0).abs() < 1e-9 && (c.y - 2.0).abs() < 1e-9,
        "c = {c:?}"
    );
}

#[test]
fn interpolation_angle_brackets() {
    let d = draw("A:(0,0)\nB:(2,0)\nbox wid 0.1 ht 0.1 at 0.5 <A,B>");
    let Shape::Box { c, .. } = &d.shapes.last().unwrap() else {
        panic!()
    };
    assert!((c.x - 1.0).abs() < 1e-9, "c = {c:?}");
}

#[test]
fn string_equality_in_if() {
    // the `"$1"==""` default-argument idiom (here without a macro)
    let d1 = draw("if \"a\" == \"\" then { box } else { circle }");
    assert!(matches!(d1.shapes[0], Shape::Circle { .. }));
    let d2 = draw("if \"\" == \"\" then { box } else { circle }");
    assert!(matches!(d2.shapes[0], Shape::Box { .. }));
}

#[test]
fn dpicopt_defaults_to_svg_backend() {
    let d = draw("if dpicopt == optSVG then { box } else { circle }");
    assert!(matches!(d.shapes[0], Shape::Box { .. }));
    // absolute values are ONE-based, oracle-checked against dpic
    // (`dpic -v` prints dpicopt=9, optMFpic=1 … optxfig=12): the dpic
    // suite's `case(dpicopt, …)` dispatch depends on them.
    assert_eq!(scalar("dpicopt").unwrap(), 9.0);
    assert_eq!(scalar("optMFpic").unwrap(), 1.0);
    assert_eq!(scalar("optPSTricks").unwrap(), 8.0);
    assert_eq!(scalar("optxfig").unwrap(), 12.0);
}

#[test]
fn dpic_svg_metric_variables_resolve() {
    // oracle: dpic 2025.08.01 `-v` prints dptextratio = 0.66, dpPPI = 96.
    assert_eq!(scalar("dptextratio").unwrap(), 0.66);
    assert_eq!(scalar("dpPPI").unwrap(), 96.0);
    // The line Dwight Aplevich gave for manual/man31.pic must evaluate.
    let d = draw(
        "if dpicopt == optSVG then { textht=11/72*dptextratio\n command \"<g style=\\\"font-family:monospace\\\" >\" }\nbox",
    );
    assert!(matches!(d.shapes[0], Shape::Box { .. }));
}

#[test]
fn exec_defines_persist_after_the_exec() {
    // a `define` inside exec'd text must register in the caller's macro
    // table (dpic behaviour) — it used to land in a discarded clone
    let d = draw("exec \"define Custom {\\\"#00ff00\\\"}\"\nbox shaded Custom");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#00ff00".into())));
}

#[test]
fn dpic_suite_define_rgb_color_machinery_works() {
    // the dpic test suite's DefineRGBColor: case() exec-dispatches on
    // dpicopt into a nested define of the colour macro — end to end,
    // Custom must resolve to the same rgb() string dpic -v emits
    let d = draw(concat!(
        "define case { exec sprintf(\"$%g\",floor($1+0.5)+1); }\n",
        "define DefineRGBColor { case(dpicopt,\n",
        "  A , B , C , D , E , F , G , H ,\n",
        "  define $1 {sprintf(\"rgb(%g,%g,%g)\",int($2*255),int($3*255),int($4*255))} ,\n",
        "  I , J , K ) }\n",
        "DefineRGBColor(Custom,0.8,0.7,0.6)\n",
        "box shaded Custom",
    ));
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("rgb(204,178,153)".into())));
    assert!(!d.warnings.iter().any(|w| w.kind == "invalid_color"));
}

#[test]
fn static_exec_arg_splice_relexes_cleanly() {
    // #280: a static `$N` inside an exec string glued the argument's
    // tokens (`box shaded "#00ff00"` → `boxshaded#00ff00`) and dropped
    // the quotes that keep `#…` from starting a comment
    let d = draw(
        "define pick { exec \"$2\" }\n\
             pick( box shaded \"#ff0000\" , box shaded \"#00ff00\" )",
    );
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#00ff00".into())));
    // keywords in the argument used to be silently dropped
    let d = draw("define pick { exec \"$1\" }\npick( box thick 3 )");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((style.thick.unwrap() - 3.0).abs() < 1e-9);
}

#[test]
fn string_splice_keeps_source_spacing() {
    // spans drive the spacing: tokens adjacent in the source stay glued …
    let d = draw("define lbl { box \"$1\" }\nlbl(2L)");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].s, "2L");
    // … and tokens the source separates keep their gap (an unquoted TeX
    // label like `$\beta V$` used to collapse into `$\betaV$`)
    let d = draw("define lbl { box \"$1\" }\nlbl($\\beta V$)");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].s, "$\\beta V$");
    // a lone quoted argument still splices as bare content (the classic
    // quote-at-use-site label idiom)
    let d = draw("define lbl { box \"$1\" }\nlbl(\"hello\")");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].s, "hello");
    // a token that renders shorter than its source span (a normalized
    // float `1.50`→`1.5`) must not skew the gap test into spurious spaces
    // — spacing comes from the source spans, not rendered lengths
    let d = draw("define lbl { box \"$1\" }\nlbl((1.50,2.50))");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].s, "(1.5,2.5)");
}

#[test]
fn svg_font_stub_and_string_sprintf_are_harmless() {
    let d = draw("box sprintf(\"x%s\", svg_font(\"Times\", 12))");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].s, "x");
}

#[test]
fn sprintf_precision_is_clamped() {
    // #284: an enormous precision must not panic/OOM — it clamps to 512
    // digits and the result is finite
    let d = draw("box sprintf(\"%.999999999f\", 1)");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].s.len(), "1.".len() + 512);
    // ordinary precision is untouched
    let d = draw("box sprintf(\"%.2f\", 3.14159)");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].s, "3.14");
}

#[test]
fn inch_suffix_and_bare_distance() {
    // `.5i` is half an inch; `move 1` / `move -0.1` advance the pen
    let d = draw("box wid .5i ht .5i");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 0.5).abs() < 1e-9, "w = {w}");
    let d2 = draw("right\nmove 1\nbox at Here");
    let Shape::Box { c, .. } = &d2.shapes.last().unwrap() else {
        panic!()
    };
    assert!(c.x > 0.9, "moved to {c:?}");
}

#[test]
fn embedded_assignment_returns_value() {
    let d = draw("if (s = 3) > 1 then { box wid s ht 0.1 }");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 3.0).abs() < 1e-9, "w = {w}");
}

#[test]
fn copy_includes_a_file() {
    // `copy "file"` splices another pic file relative to the base directory
    let dir = std::env::temp_dir().join(format!("rpic_copy_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("inc.pic"), "box wid 0.5 ht 0.5\n").unwrap();
    let pic = parse_in_dir("copy \"inc.pic\"\ncircle", Some(dir.as_path())).unwrap();
    let d = eval(&pic).unwrap();
    assert!(d.shapes.iter().any(|s| matches!(s, Shape::Box { .. })));
    assert!(d.shapes.iter().any(|s| matches!(s, Shape::Circle { .. })));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn paren_position_coordinate() {
    // `.x`/`.y` on a parenthesised position expression
    let d = draw("A:(0,0)\nB:(3,1)\nbox wid (B-A).x ht (B-A).y at 0,-2");
    let Shape::Box { w, h, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(
        (*w - 3.0).abs() < 1e-9 && (*h - 1.0).abs() < 1e-9,
        "{w} x {h}"
    );
}

#[test]
fn arrowhead_size_follows_globals() {
    // arrowht/arrowwid control the rendered arrowhead, not a hardcoded size
    let d = draw("arrowht = 0.3; arrowwid = 0.2\narrow right 1");
    let Shape::Path { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(
        (style.arrow_ht - 0.3).abs() < 1e-9,
        "ht = {}",
        style.arrow_ht
    );
    assert!(
        (style.arrow_wid - 0.2).abs() < 1e-9,
        "wid = {}",
        style.arrow_wid
    );
}

#[test]
fn scaling_existing_geometry_scales_arrowhead_metadata() {
    // manual/man35 draws at a temporary scale, then restores `scale`.
    // The points are scaled at restore time, and the arrowhead dimensions
    // attached to the already-emitted path must scale with them.
    let factor = 6.6 / 8.2;
    let d = draw("scale = 6.6/8.2\nline <-\nscale = 1");
    let Shape::Path { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(
        (style.arrow_ht - 0.1 * factor).abs() < 1e-9,
        "ht = {}",
        style.arrow_ht
    );
    assert!(
        (style.arrow_wid - 0.05 * factor).abs() < 1e-9,
        "wid = {}",
        style.arrow_wid
    );
}

#[test]
fn dpic_default_env_values_are_readable() {
    assert!((scalar("textoffset").unwrap() - 2.0 / 72.0).abs() < 1e-9);
    assert!((scalar("textht").unwrap() - (11.0 / 72.0) * 0.66).abs() < 1e-9);
    assert!((scalar("arrowhead").unwrap() - 1.0).abs() < 1e-9);
    assert!((scalar("linethick").unwrap() - 0.8).abs() < 1e-9);
    assert_eq!(scalar("margin").unwrap(), 0.0);
    assert_eq!(scalar("topmargin").unwrap(), 0.0);
    assert_eq!(scalar("rightmargin").unwrap(), 0.0);
    assert_eq!(scalar("bottommargin").unwrap(), 0.0);
    assert_eq!(scalar("leftmargin").unwrap(), 0.0);
    assert_eq!(
        scalar("maxanimrepeat").unwrap(),
        DEFAULT_MAX_ANIMATION_REPEAT as f64
    );
    assert_eq!(
        scalar("maxanimseconds").unwrap(),
        DEFAULT_MAX_ANIMATION_SECONDS
    );
}

#[test]
fn font_attrs_bind_per_string_like_ljust() {
    // after the string: binds to the preceding one
    let d = draw("box \"a\" bold \"b\" italic fontsize 9");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(text[0].bold && !text[0].italic && text[0].size_pt.is_none());
    assert!(text[1].italic && !text[1].bold && text[1].size_pt == Some(9.0));
    // before any string: binds to the next one only
    let d = draw("box bold \"a\" \"b\"");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(text[0].bold && !text[1].bold);
    // mono and font "…" set the family
    let d = draw("box \"a\" mono \"b\" font \"Georgia\"");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].family.as_deref(), Some("monospace"));
    assert_eq!(text[1].family.as_deref(), Some("Georgia"));
}

#[test]
fn font_attrs_feed_fit_and_bbox() {
    let plain = draw("box \"word\" fit");
    let bold = draw("box \"word\" bold fit");
    let big = draw("box \"word\" fontsize 22 fit");
    assert!(bold.bbox.width() > plain.bbox.width());
    assert!(big.bbox.width() > bold.bbox.width());
    assert!(big.bbox.height() > plain.bbox.height());
    // standalone text: default height follows the fontsize ratio
    let plain = draw("\"word\"");
    let big = draw("\"word\" fontsize 22");
    assert!(big.bbox.height() > 1.5 * plain.bbox.height());
}

#[test]
fn font_attrs_reject_bad_sizes() {
    let e = eval(&parse("box \"x\" fontsize 0").unwrap()).unwrap_err();
    assert!(e.msg.contains("positive number of points"), "{}", e.msg);
    let e = eval(&parse("box \"x\" fontsize -3").unwrap()).unwrap_err();
    assert!(e.msg.contains("positive number of points"), "{}", e.msg);
}

#[test]
fn font_attr_words_stay_usable_as_variables() {
    // `bold`/`italic`/`mono` only act in attribute position; as plain
    // variables in expressions they keep their classic meaning
    let d = draw("bold = 2\nbox wid bold \"x\"");
    assert!((d.bbox.width() - 2.0).abs() < 0.05, "{}", d.bbox.width());
}

#[test]
fn with_start_end_edge_aligns_closed_objects() {
    // #240: `with .start at X` / `with .end at X` edge-align, not center.
    // right dir: B.start (its .w) on A.end=(1,0) → B centered at 1.2
    let d = draw("A: box wid 1 ht 0.5\nB: box wid 0.4 ht 0.4 with .start at A.end");
    let Shape::Box { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!((c.x - 1.2).abs() < 1e-9, "B.c.x = {}", c.x);
    // .end anchor: B.end (its .e) on A.start=(1.5,0) → B centered at 1.3
    let d = draw("A: box wid 1 ht 0.5 at (2,0)\nB: box wid 0.4 ht 0.4 with .end at A.start");
    let Shape::Box { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!((c.x - 1.3).abs() < 1e-9, "B.c.x = {}", c.x);
    // vertical up: .start maps to the south edge → B centered at y=0.7
    let d = draw("up\nA: box wid 0.5 ht 1 at (0,0)\nB: box wid 0.4 ht 0.4 with .start at A.end");
    let Shape::Box { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!((c.y - 0.7).abs() < 1e-9, "B.c.y = {}", c.y);
    // .c anchor unchanged: B centered on A.e=(1,0)
    let d = draw("A: box wid 1 ht 0.5\nB: box wid 0.4 with .c at A.e");
    let Shape::Box { c, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!((c.x - 1.0).abs() < 1e-9, "B.c.x = {}", c.x);
}

#[test]
fn previous_is_a_synonym_for_last() {
    // #240: pikchr `previous` == `last`
    let a = crate::to_svg(&draw("box\ncircle at previous.e rad 0.1"));
    let b = crate::to_svg(&draw("box\ncircle at last.e rad 0.1"));
    assert_eq!(a, b);
    // `previous box`, `2nd previous box` parse and resolve
    assert!(eval(&parse("box; box\ncircle at previous box.n").unwrap()).is_ok());
    assert!(eval(&parse("box; box; box\ncircle at 2nd previous box.n").unwrap()).is_ok());
    // …and it is contextual: as a variable or macro name it is what dpic
    // makes of it (collision corpus, rpic-papers cola/tools)
    let ctl = crate::to_svg(&draw("zz = 2\nbox wid zz"));
    assert_eq!(crate::to_svg(&draw("previous = 2\nbox wid previous")), ctl);
    let ctl = crate::to_svg(&draw("define zz { box }\nzz"));
    assert_eq!(
        crate::to_svg(&draw("define previous { box }\nprevious")),
        ctl
    );
}

#[test]
fn aligned_rotates_label_to_segment_angle() {
    // #240: aligned sets the label rotation to the segment angle, readable
    let d = draw("line from (0,0) to (2,2) \"up\" aligned");
    let Shape::Path { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(
        (text[0].rotate.unwrap() - 45.0).abs() < 1e-6,
        "{:?}",
        text[0].rotate
    );
    // horizontal → no rotation (upright, byte-identical to a plain label)
    let d = draw("line right 2 \"flat\" aligned");
    let Shape::Path { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].rotate, None);
    // leftward → normalized to stay readable (not 180)
    let d = draw("line from (2,0) to (0,0) \"back\" aligned");
    let Shape::Path { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].rotate, None); // 180 → 0 (upright)
}

#[test]
fn big_small_size_labels() {
    // #240: pikchr big/small sugar over fontsize (1.5× / 0.7× of 11pt)
    let d = draw("box \"a\" big \"b\" small");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].size_pt, Some(16.5));
    assert!((text[1].size_pt.unwrap() - 7.7).abs() < 1e-9);
    // no ignored_attribute warning
    let d = draw("box \"a\" big");
    assert!(d.warnings.is_empty());
}

#[test]
fn rotated_binds_per_string_and_grows_fit() {
    let d = draw("box \"a\" rotated 45 \"b\"");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].rotate, Some(45.0));
    assert_eq!(text[1].rotate, None);
    // a rotated label needs a taller fit box
    let plain = draw("box \"long caption\" fit");
    let rot = draw("box \"long caption\" rotated 30 fit");
    assert!(rot.bbox.height() > plain.bbox.height());
    // standalone rotated text: canvas covers the rotated extent
    let plain = draw("\"long caption text\"");
    let rot = draw("\"long caption text\" rotated 90");
    assert!(rot.bbox.height() > 2.0 * plain.bbox.height());
}

#[test]
fn color_literals_evaluate_to_hex() {
    let d = draw("box shaded rgb(27,94,32)");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#1b5e20".into())));
    let d = draw("box shaded 0x1B5E20");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#1b5e20".into())));
    // expressions inside rgb()
    let d = draw("v = 200\nbox shaded rgb(v, v/2, 0)");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#c86400".into())));
}

#[test]
fn color_literals_reject_out_of_range() {
    let e = eval(&parse("box shaded rgb(300,0,0)").unwrap()).unwrap_err();
    assert!(e.msg.contains("0-255"), "{}", e.msg);
    let e = eval(&parse("box shaded 0x1FFFFFF").unwrap()).unwrap_err();
    assert!(e.msg.contains("0-0xFFFFFF"), "{}", e.msg);
}

#[test]
fn xcolor_names_resolve_to_their_rgb() {
    // a dvips name browsers can't render maps to its dvipsnam.def RGB …
    let d = draw("box shaded \"Dandelion\"");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#ffb529".into())));
    assert!(!d.warnings.iter().any(|w| w.kind == "invalid_color"));
    // … while an xcolor name that is ALSO a CSS keyword stays as written
    // (browsers already render it; the dvips value differs)
    let d = draw("box shaded \"Goldenrod\"");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("Goldenrod".into())));
}

#[test]
fn unknown_colour_name_warns_valid_stays_quiet() {
    // a typo / unknown colour name is flagged (with a suggestion) …
    let d = draw("box shaded \"crimsom\"");
    let w = d
        .warnings
        .iter()
        .find(|w| w.kind == "invalid_color")
        .expect("expected an invalid_color warning");
    assert!(w.hint.as_deref().unwrap_or("").contains("crimson"), "{w:?}");
    // #333: the warning carries the colour token's span so editors can jump to
    // and underline it — `"crimsom"` sits at cols 12..21 of `box shaded "…"`.
    assert_eq!(w.line, Some(1), "{w:?}");
    assert_eq!(w.col, Some(12), "{w:?}");
    assert_eq!(w.end_col, Some(21), "{w:?}");
    // … but the shape still renders with the passed-through colour (advisory)
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("crimsom".into())));
    // valid CSS, xcolor, hex, rgb() and resolved variables stay quiet
    for src in [
        "box shaded \"crimson\"",
        "box shaded \"Dandelion\"",
        "box shaded \"#1b5e20\"",
        "box outlined \"rgb(1,2,3)\"",
        "c = 0x2f855a\nbox shaded c",
    ] {
        let d = draw(src);
        assert!(
            !d.warnings.iter().any(|w| w.kind == "invalid_color"),
            "unexpected invalid_color for `{src}`: {:?}",
            d.warnings
        );
    }
}

#[test]
fn color_attributes_reject_svg_paint_urls_and_css_functions() {
    for (src, want) in [
        ("box shaded \"url(https://example.invalid/p.svg#x)\"", "url"),
        ("box outlined \"url (#stroke)\"", "url"),
        ("box hatch hatchcolor \"url(#hatch)\"", "url"),
        ("box gradient \"white\" \"url(#grad)\"", "url"),
        ("box shaded \"var(--pic-fill)\"", "CSS variables"),
        (
            "box shaded \"linear-gradient(red, blue)\"",
            "unsupported CSS colour function",
        ),
        (
            "box shaded \"-webkit-linear-gradient(red, blue)\"",
            "unsupported CSS colour function",
        ),
    ] {
        let err = eval(&parse(src).unwrap()).unwrap_err();
        assert!(err.msg.contains(want), "{src}: {}", err.msg);
    }
}

#[test]
fn color_literal_words_stay_classic_elsewhere() {
    // `rotated` as a variable; `rgb` as a macro name; quoted colors as before
    let d = draw("rotated = 2\nbox wid rotated");
    assert!((d.bbox.width() - 2.0).abs() < 0.05);
    let d = draw("define rgb { box }\nrgb");
    assert_eq!(d.shapes.len(), 1);
    let d = draw("box shaded \"#1b5e20\"");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#1b5e20".into())));
}

#[test]
fn hex_number_literals_lex_as_numbers() {
    // 0x literals are plain numbers everywhere, not just colors
    let d = draw("box wid 0x2 ht 0x1");
    assert!((d.bbox.width() - 2.0).abs() < 0.05, "{}", d.bbox.width());
}

#[test]
fn color_from_variable_and_expression() {
    // a colour held in a variable resolves (previously emitted as the raw
    // name, e.g. `stroke="c"`, which no renderer understands)
    let d = draw("c = 0x2f855a\nbox shaded c");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#2f855a".into())));
    // outlined + variable
    let d = draw("c = 0x123456\nbox outlined c");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.stroke.as_deref(), Some("#123456"));
    // a parenthesised expression in colour position, incl. arithmetic
    let d = draw("base = 0xff0000\nbox shaded (base + 0x10)");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#ff0010".into())));
    // a variable holding an out-of-range value errors like a literal
    let e = eval(&parse("c = 0x1000000\nbox outlined c").unwrap()).unwrap_err();
    assert!(e.msg.contains("0-0xFFFFFF"), "{}", e.msg);
    // a bareword that is NOT a variable stays a literal colour name
    let d = draw("box outlined red");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.stroke.as_deref(), Some("red"));
}

#[test]
fn color_string_hex_is_normalised() {
    // a quoted 0xRRGGBB string (easy mistake — the bare literal works) is
    // converted to #rrggbb instead of passing through to invalid SVG
    let d = draw("box shaded \"0x2f855a\"");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#2f855a".into())));
    // short 0xRGB form too
    let d = draw("box shaded \"0xABC\"");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("#abc".into())));
    // a genuine CSS colour name is untouched
    let d = draw("box shaded \"crimson\"");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(style.fill, Some(Fill::Color("crimson".into())));
}

#[test]
fn thin_sets_a_lighter_stroke() {
    // `thin` (pikchr-flavoured, no value) = ⅔ of the default linethick (0.8)
    let d = draw("box thin");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(
        (style.thick.unwrap() - 0.8 * 2.0 / 3.0).abs() < 1e-9,
        "{:?}",
        style.thick
    );
    // it tracks the current linethick
    let d = draw("linethick = 3\nline thin");
    let Shape::Path { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(
        (style.thick.unwrap() - 2.0).abs() < 1e-9,
        "{:?}",
        style.thick
    );
    // explicit `thick <n>` is unaffected
    let d = draw("box thick 2");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((style.thick.unwrap() - 2.0).abs() < 1e-9);
    // `thin` is still usable as a plain identifier is NOT — it is a keyword
    // now (like `thick`); assert it parses as the attribute, not a var
    assert!(parse("box thin").is_ok());
}

#[test]
fn canvas_stmt_fixes_the_page_rect() {
    let d = draw("canvas from (0,0) to (4,3)\nbox at (1,1)");
    let c = d.canvas.unwrap();
    assert_eq!((c.min.x, c.min.y, c.max.x, c.max.y), (0.0, 0.0, 4.0, 3.0));
    // corners in either order, and place references both work
    let d = draw("F: box wid 3 ht 2 at (1.5,1) invis\ncanvas from F.ne to F.sw");
    let c = d.canvas.unwrap();
    assert_eq!((c.min.x, c.min.y, c.max.x, c.max.y), (0.0, 0.0, 3.0, 2.0));
    // last statement wins
    let d = draw("canvas from (0,0) to (9,9)\ncanvas from (0,0) to (1,1)\nbox");
    assert_eq!(d.canvas.unwrap().max.x, 1.0);
}

#[test]
fn canvas_stmt_is_inert_as_a_variable() {
    // `canvas = 3` stays a plain assignment; only `canvas from …` triggers
    let d = draw("canvas = 3\nbox wid canvas");
    assert!(d.canvas.is_none());
    // painted bbox includes the stroke — compare loosely
    assert!((d.bbox.width() - 3.0).abs() < 0.05, "{}", d.bbox.width());
}

#[test]
fn canvas_stmt_rejects_degenerate_rects() {
    let e = eval(&parse("canvas from (0,0) to (0,3)").unwrap()).unwrap_err();
    assert!(e.msg.contains("positive width and height"), "{}", e.msg);
}

#[test]
fn canvas_stmt_scales_with_the_picture() {
    // `scale = 2`: canvas given in user units, halved internally
    let d = draw("scale = 2\ncanvas from (0,0) to (8,6)\nbox");
    let c = d.canvas.unwrap();
    assert!((c.max.x - 4.0).abs() < 1e-9 && (c.max.y - 3.0).abs() < 1e-9);
    // maxps clamps the *page* (the fixed canvas), not the content bbox
    let d = draw("maxpswid = 2\ncanvas from (0,0) to (4,3)\nbox wid 1");
    let c = d.canvas.unwrap();
    assert!((c.width() - 2.0).abs() < 1e-6, "{}", c.width());
    assert!((d.bbox.width() - 0.5).abs() < 0.05, "{}", d.bbox.width());
}

#[test]
fn canvas_stmt_propagates_out_of_blocks_translated() {
    // canvas is global like variables; a block's rect lands in parent space
    let d = draw("box wid 1 ht 1 at (0.5,0.5)\n[ canvas from (0,0) to (2,1) ] with .sw at (0,0)");
    let c = d.canvas.unwrap();
    assert!((c.min.x - 0.0).abs() < 1e-9, "{}", c.min.x);
    assert!((c.width() - 2.0).abs() < 1e-9);
}

#[test]
fn canvas_margin_vars_are_scaled_dimensions() {
    let d = draw("margin = 1; topmargin = 0.5; rightmargin = 0.25; line right");
    assert_eq!(
        d.canvas_margin,
        CanvasMargin {
            top: 1.5,
            right: 1.25,
            bottom: 1.0,
            left: 1.0,
        }
    );

    let d = draw("scale = 2; margin = 1; topmargin = 1; line right");
    assert_eq!(
        d.canvas_margin,
        CanvasMargin {
            top: 1.0,
            right: 0.5,
            bottom: 0.5,
            left: 0.5,
        }
    );

    let d = draw("margin = 1; scale = 2; line right");
    assert_eq!(
        d.canvas_margin,
        CanvasMargin {
            top: 1.0,
            right: 1.0,
            bottom: 1.0,
            left: 1.0,
        }
    );
}

#[test]
fn print_statements_collect_diagnostics() {
    let d = draw("print 5.5\nprint 5.5%2\nprint \"hello\"\nprint sprintf(\"x=%g\", 1.25)");
    assert_eq!(d.diagnostics, ["5.5", "0", "hello", "x=1.25"]);

    let d = draw("[ print \"inside\"; box ]\nprint 7");
    assert_eq!(d.diagnostics, ["inside", "7"]);
}

#[test]
fn command_and_sh_are_silent_noops() {
    // Policy (#129): `command` raw backend text is never injected and `sh`
    // is never executed. Both are tolerated so dpic sources keep
    // compiling, and they emit no diagnostic lines and no shapes.
    let d = draw("box wid 1 ht 1\nsh \"echo hi\"\ncommand \"</g>\"\nbox wid 1 ht 1");
    assert!(d.diagnostics.is_empty(), "{:?}", d.diagnostics);
    assert_eq!(d.shapes.len(), 2);

    // Geometry flows across the skipped directives unchanged: the second
    // box lands exactly where it would without them.
    let plain = draw("box wid 1 ht 1\nbox wid 1 ht 1");
    assert_eq!(d.bbox, plain.bbox);
}

#[test]
fn gradient_style_records_stops_and_angle() {
    let d = draw("box gradient \"steelblue\" \"white\" gradientangle 45");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    let g = style.gradient.as_ref().expect("expected gradient");
    assert_eq!(g.from, "steelblue");
    assert_eq!(g.to, "white");
    assert!((g.angle - 45.0).abs() < 1e-9);
    assert!(style.fill_open);

    // gradientangle alone creates the default black-to-white gradient,
    // mirroring how `hatchangle` alone creates a default hatch
    let d = draw("box gradientangle 90");
    let Shape::Box { style, .. } = &d.shapes[0] else {
        panic!()
    };
    let g = style.gradient.as_ref().unwrap();
    assert_eq!((g.from.as_str(), g.to.as_str()), ("black", "white"));
}

fn fake_math(tex: &str, font_pt: f64) -> Result<crate::math::MathSpan, String> {
    if tex.contains("boom") {
        return Err("fake parse error".into());
    }
    let em = font_pt / 72.0;
    Ok(crate::math::MathSpan {
        svg: format!("<svg width=\"9.6\" height=\"14.08\"><!--{tex}--></svg>"),
        width: 2.0 * em,
        height: 0.8 * em,
        depth: 0.2 * em,
    })
}

#[test]
fn texlabels_routes_dollar_labels_through_the_math_hook() {
    crate::math::set_math_renderer(fake_math);

    // off by default: no math span even with a renderer registered
    let d = draw("box \"$x$\"");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(text[0].math.is_none());

    // on: fully $-delimited labels are typeset; others stay literal
    let d = draw("texlabels = 1\nbox \"$x$\" \"plain\" \"$a$b$\"");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    let m = text[0].math.as_ref().expect("math span");
    assert!((m.width - 2.0 * 11.0 / 72.0).abs() < 1e-9);
    assert!(text[0].s.contains("$x$")); // literal kept for fallback
    assert!(text[1].math.is_none());
    assert!(text[2].math.is_none()); // inner `$` disqualifies

    // exact metrics drive the text bbox (2 em wide, not 3 chars * 0.6 em)
    let d = draw("texlabels = 1\n\"$x$\" at (0,0)");
    assert!(
        (d.bbox.width() - 2.0 * 11.0 / 72.0).abs() < 0.02,
        "{}",
        d.bbox.width()
    );

    // renderer failure: literal fallback plus a diagnostic, never an error
    let d = draw("texlabels = 1\nbox \"$boom$\"");
    let Shape::Box { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(text[0].math.is_none());
    assert!(
        d.diagnostics.iter().any(|l| l.contains("fake parse error")),
        "{:?}",
        d.diagnostics
    );
}

#[test]
fn dot_is_a_solid_circle_with_dotrad_default() {
    let d = draw("dot at (0.5, 0.5)");
    let Shape::Circle { r, style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((r - 0.035).abs() < 1e-9);
    assert_eq!(style.fill, Some(Fill::Gray(0.0)));

    // dotrad env var + attribute overrides
    let d = draw("dotrad = 0.06\ndot\ndot rad 0.1 shaded \"red\"");
    let Shape::Circle { r, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((r - 0.06).abs() < 1e-9);
    let Shape::Circle { r, style, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!((r - 0.1).abs() < 1e-9);
    assert_eq!(style.fill, Some(Fill::Color("red".into())));

    // contextual: dot stays usable as a variable
    let d = draw("dot = 2\nbox wid dot ht 0.3");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((w - 2.0).abs() < 1e-9);

    // dots are circles for ordinals
    let d = draw("dot at (0,0)\nbox at last circle + (0.5, 0)");
    assert_eq!(d.shapes.len(), 2);
}

#[test]
fn class_attribute_and_statement_set_shape_classes() {
    // inline attribute, and append composition
    let d = draw("box class \"critical\" class \"hot\"");
    assert_eq!(d.shape_classes[0].as_deref(), Some("critical hot"));

    // statement form by label, by ordinal, and reaching macro-drawn shapes
    let d = draw(
        "define wire { line right 0.5 }\nA: box\nwire()\nclass A \"node\"\nclass last line \"bus\"",
    );
    assert_eq!(d.shape_classes[0].as_deref(), Some("node"));
    assert_eq!(d.shape_classes[1].as_deref(), Some("bus"));

    // `class` stays usable as a plain variable
    let d = draw("class = 2\nbox wid class ht 1");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((w - 2.0).abs() < 1e-9);
}

#[test]
fn class_validates_names_and_targets() {
    let e = eval(&parse("box class \"a<b\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("invalid class name"), "{e}");

    let e = eval(&parse("box class \"2fast\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("invalid class name"), "{e}");

    let e = eval(&parse("A: (0,0)\nclass A \"x\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("no drawn shape"), "{e}");
}

#[test]
fn class_composes_with_animate_on_the_same_shape() {
    // The class hook and the animation layer share the `s<N>` contract:
    // both must resolve to the same shape index, and adding a class must
    // not disturb the animation target.
    let d = draw(
        "A: box\ncircle\nanimate A with \"pop\"\nclass A \"critical\"\nanimate last circle with \"fade\"\nclass last circle \"soft\"",
    );
    assert_eq!(d.anims.len(), 2);
    assert_eq!(d.anims[0].shape, 0);
    assert_eq!(d.anims[1].shape, 1);
    assert_eq!(d.shape_classes[0].as_deref(), Some("critical"));
    assert_eq!(d.shape_classes[1].as_deref(), Some("soft"));
}

#[test]
fn class_inside_block_survives_flattening() {
    let d = draw("[ box class \"in\"; circle ]");
    assert_eq!(d.shape_classes[0].as_deref(), Some("in"));
    assert_eq!(d.shape_classes[1], None);

    let e = eval(&parse("[ box ] class \"x\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("block"), "{e}");
}

#[test]
fn link_attribute_and_statement_set_shape_links() {
    // inline attribute; reapplying replaces (last one wins)
    let d = draw("box link \"https://rpic.dev\" link \"https://rpic.dev/docs\"");
    assert_eq!(d.shape_links[0].as_deref(), Some("https://rpic.dev/docs"));

    // statement form by label, by ordinal, and reaching macro-drawn shapes
    let d = draw(
        "define wire { line right 0.5 }\nA: box\nwire()\nlink A \"https://a.dev\"\nlink last line \"#sec\"",
    );
    assert_eq!(d.shape_links[0].as_deref(), Some("https://a.dev"));
    assert_eq!(d.shape_links[1].as_deref(), Some("#sec"));

    // `link` stays usable as a plain variable
    let d = draw("link = 2\nbox wid link ht 1");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((w - 2.0).abs() < 1e-9);

    // class and link compose on the same shape
    let d = draw("box class \"hot\" link \"https://rpic.dev\"");
    assert_eq!(d.shape_classes[0].as_deref(), Some("hot"));
    assert_eq!(d.shape_links[0].as_deref(), Some("https://rpic.dev"));
}

#[test]
fn link_validates_urls_and_targets() {
    let e = eval(&parse("box link \"\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("must not be empty"), "{e}");

    let e = eval(&parse("box link \"has space\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("whitespace"), "{e}");

    let e = eval(&parse("box link \"javascript:alert(1)\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("not allowed"), "{e}");
    let e = eval(&parse("box link \"JavaScript:alert(1)\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("not allowed"), "{e}");
    let e = eval(&parse("box link \"data:text/html,x\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("not allowed"), "{e}");

    let e = eval(&parse("A: (0,0)\nlink A \"https://a.dev\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("no drawn shape"), "{e}");
}

#[test]
fn link_inside_block_survives_flattening() {
    let d = draw("[ box link \"https://in.dev\"; circle ]");
    assert_eq!(d.shape_links[0].as_deref(), Some("https://in.dev"));
    assert_eq!(d.shape_links[1], None);

    let e = eval(&parse("[ box ] link \"https://x.dev\"").unwrap()).unwrap_err();
    assert!(e.msg.contains("block"), "{e}");
}

#[test]
fn open_object_width_height_attrs_are_arrowhead_dimensions() {
    let d = draw("arrowwid = 0.2; arrowht = 0.3\nA: line right 2\nbox wid (A.wid) ht (A.ht)");
    assert_box_size(&d.shapes[1], 0.2, 0.3);

    let d = draw("arrowwid = 0.12; arrowht = 0.34\nA: move right 2\nbox wid (A.wid) ht (A.ht)");
    assert_box_size(&d.shapes[1], 0.12, 0.34);

    let d = draw(
        "arrowwid = 0.23; arrowht = 0.31\nA: spline from (0,0) to (2,1)\nbox wid (A.wid) ht (A.ht)",
    );
    assert_box_size(&d.shapes[1], 0.23, 0.31);
}

#[test]
fn radius_and_diameter_attrs_are_type_specific() {
    let d = draw("B: box rad 0.1 wid 1 ht 1\nbox wid (B.rad) ht 0.3");
    assert_box_size(&d.shapes[1], 0.1, 0.3);

    let d = draw("C: arc rad 0.7 from (0,0) to (0,1.4)\nbox wid (C.rad) ht (C.diam)");
    assert_box_size(&d.shapes[1], 0.7, 1.4);
}

#[test]
fn invalid_type_scalar_attrs_match_dpic_zero() {
    let prog = parse(
        "E: ellipse wid 2 ht 1\nB: box wid 1 ht 1\nA: arc rad .5\n\
             e_rad = E.rad\ne_diam = E.diam\nb_diam = B.diam\na_len = A.len",
    )
    .unwrap();
    let mut st = State::new();
    st.eval_stmts(&prog.stmts).unwrap();
    assert_eq!(st.vars["e_rad"], 0.0);
    assert_eq!(st.vars["e_diam"], 0.0);
    assert_eq!(st.vars["b_diam"], 0.0);
    assert_eq!(st.vars["a_len"], 0.0);
}

#[test]
fn arrowhead_type_open_vs_filled() {
    // default is a filled head; `arrowhead = 0` is an open (two-stroke) head
    let d = draw("arrow right 1");
    let Shape::Path { style, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(style.arrow_filled, "default should be filled");
    let d2 = draw("arrowhead = 0\narrow right 1");
    let Shape::Path { style, .. } = &d2.shapes[0] else {
        panic!()
    };
    assert!(!style.arrow_filled, "arrowhead=0 should be open");

    let d3 = draw("arrowhead = 0\nline <- 1 up");
    let Shape::Path { style, .. } = &d3.shapes[0] else {
        panic!()
    };
    assert!(style.arrow_filled, "`<- 1` should override the global");

    let d4 = draw("line <- 0 up");
    let Shape::Path { style, .. } = &d4.shapes[0] else {
        panic!()
    };
    assert!(!style.arrow_filled, "`<- 0` should override the global");
}

#[test]
fn maxps_clamps_oversized_drawing() {
    // larger than the default 8.5x11in page → scaled down to fit
    let d = draw("box wid 20 ht 30");
    assert!(
        d.bbox.width() <= 8.5 + 1e-6 && d.bbox.height() <= 11.0 + 1e-6,
        "{}x{}",
        d.bbox.width(),
        d.bbox.height()
    );
    // raising the limits disables the clamp
    let d2 = draw("maxpsht = 200; maxpswid = 50\nbox wid 20 ht 30");
    assert!(
        (d2.bbox.height() - (30.0 + DEFAULT_STROKE_IN)).abs() < 1e-6,
        "h = {}",
        d2.bbox.height()
    );
    // a small drawing is untouched
    let d3 = draw("box wid 2 ht 1");
    assert!((d3.bbox.width() - (2.0 + DEFAULT_STROKE_IN)).abs() < 1e-6);

    let d4 = draw("maxpswid = 2; maxpsht = 100\nmargin = 1\nbox wid 1 ht 0.5");
    assert!(
        d4.bbox.width() + d4.canvas_margin.horizontal() <= 2.0 + 1e-6,
        "canvas width = {}",
        d4.bbox.width() + d4.canvas_margin.horizontal()
    );
    assert!(
        d4.canvas_margin.left < 1.0 && d4.canvas_margin.right < 1.0,
        "{:?}",
        d4.canvas_margin
    );
}

#[test]
fn block_variable_assignments_are_local() {
    let d = draw("x = 1\n[ x = 5 ]\nbox wid x ht 0.3");
    let Shape::Box { w, .. } = d.shapes.last().unwrap() else {
        panic!()
    };
    assert!((*w - 1.0).abs() < 1e-9, "w = {w}");

    assert!(eval(&parse("[ x = 5 ]\nbox wid x ht 0.3").unwrap()).is_err());
}

#[test]
fn block_env_assignments_are_local() {
    let d = draw("[ boxwid = 2; box ]\nbox");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 2.0).abs() < 1e-9, "inner w = {w}");
    let Shape::Box { w, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!((*w - 0.75).abs() < 1e-9, "outer w = {w}");
}

#[test]
fn block_mutating_var_assignments_update_inherited_vars() {
    let d = draw("x = 1\n[ x := 5 ]\nbox wid x ht 0.3");
    let Shape::Box { w, .. } = d.shapes.last().unwrap() else {
        panic!()
    };
    assert!((*w - 5.0).abs() < 1e-9, "w = {w}");

    let d = draw("x = 1\n[ x += 2 ]\nbox wid x ht 0.3");
    let Shape::Box { w, .. } = d.shapes.last().unwrap() else {
        panic!()
    };
    assert!((*w - 3.0).abs() < 1e-9, "w = {w}");

    assert!(eval(&parse("[ x = 1; x += 2 ]\nbox wid x ht 0.3").unwrap()).is_err());

    let d = draw("boxwid = 0.75\n[ boxwid := 2; box ]\nbox");
    let Shape::Box { w, .. } = &d.shapes[1] else {
        panic!()
    };
    assert!((*w - 0.75).abs() < 1e-9, "outer w = {w}");
}

#[test]
fn figuras_examples_compile() {
    // a few of André Leite's figures drawn with raw primitives
    // (examples/figuras/) — they must keep compiling/drawing.
    for src in [
        include_str!("../../../../examples/figuras/fig01.pic"),
        include_str!("../../../../examples/figuras/fig36.pic"),
        include_str!("../../../../examples/figuras/fig40.pic"),
    ] {
        let d = eval(&parse(src).unwrap()).unwrap();
        assert!(!d.shapes.is_empty());
    }
}

#[test]
fn lib3d_examples_compile() {
    // The lib3D shim (3D -> 2D axonometric projection) and its demos must
    // keep compiling and drawing. The demos `copy` the shim; splice it in.
    let shim = include_str!("../../../../examples/lib3d/lib3d.pic");
    for body in [
        include_str!("../../../../examples/lib3d/frame.pic"),
        include_str!("../../../../examples/lib3d/views.pic"),
    ] {
        let src = body.replace("copy \"lib3d.pic\"", shim);
        let d = eval(&parse(&src).unwrap()).unwrap();
        assert!(!d.shapes.is_empty());
    }
}

#[test]
fn brace_ncount_as_place() {
    // `{expr}th last box` — a brace-counted ordinal used as a place
    let d =
        draw("box at 0,0\nbox at 2,0\nbox at 4,0\narrow from {2}th last box.e to {1}th last box.w");
    let Shape::Path { pts, .. } = d.shapes.last().unwrap() else {
        panic!()
    };
    assert!(pts[0].x > 2.0 && pts.last().unwrap().x < 4.0, "{pts:?}");
}

#[test]
fn dpic_unit_suffix() {
    // `72bp__` == 72 * scale/72 == 1 inch
    let d = draw("box wid 72bp__ ht 0.3");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 1.0).abs() < 1e-9, "w = {w}");
}

#[test]
fn block_sees_outer_labels() {
    // a label defined before a block is visible (read-only) inside it
    let d = draw("A: (0,0)\n[ line from A to (2,0) ]");
    assert!(
        d.shapes.iter().any(|s| matches!(s, Shape::Path { .. })),
        "block should draw a line referencing the outer label A"
    );
    // outer labels must not pollute the block's `last`/nth: a box drawn
    // before the block isn't the block's `last box`.
    assert!(eval(&parse("box\n[ circle; \"x\" at last box ]").unwrap()).is_err());
}

#[test]
fn arg_count_macro() {
    // `$+` is the number of arguments passed to the current macro
    let d = draw("define cnt { $+ }\nx = cnt(a, b, c)\nbox wid x ht 0.3");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 3.0).abs() < 1e-9, "w = {w}");
}

#[test]
fn exec_evaluates_generated_pic_in_macro_arg_scope() {
    let d = draw(
        "define array { for i_array=2 to $+ do { exec sprintf(\"$1[%g] = $%g\", i_array-1, i_array) } }\narray(a, 0, 1, 3)\nbox wid a[2] ht a[3]",
    );
    let Shape::Box { w, h, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(
        (*w - 1.0).abs() < 1e-9 && (*h - 3.0).abs() < 1e-9,
        "{w} x {h}"
    );
}

#[test]
fn exec_unescapes_generated_quoted_text() {
    let d = draw("exec sprintf(\"\\\"x\\\" at Here\")");
    let Shape::Text { text, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(text[0].s, "x");
}

#[test]
fn macro_token_pasting_concatenates_adjacent_args() {
    let d = draw("define mark { $1$2: (1,0) }\nmark(A,B)\nbox wid 0.2 ht 0.2 at AB");
    let Shape::Box { c, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(c.dist(Point::new(1.0, 0.0)) < 1e-9, "c = {c:?}");
}

#[test]
fn macro_string_substitution_preserves_dot_prefixed_arguments() {
    let d = draw("define label { \"$1\"; \"$2\" }\nlabel(.ne,above)");
    let labels: Vec<&str> = d
        .shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Text { text, .. } => Some(text[0].s.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(labels, [".ne", "above"]);
}

#[test]
fn recursive_macro_terminates() {
    // a self-calling macro bounded by `if`: textual pre-expansion would
    // diverge, but lazy (eval-time) expansion of the taken branch stops it.
    let d = draw("define rec { if $1 <= 0 then { circle } else { box; rec($1-1) } }\nrec(3)");
    let boxes = d
        .shapes
        .iter()
        .filter(|s| matches!(s, Shape::Box { .. }))
        .count();
    let circles = d
        .shapes
        .iter()
        .filter(|s| matches!(s, Shape::Circle { .. }))
        .count();
    assert_eq!((boxes, circles), (3, 1), "shapes = {:?}", d.shapes.len());
}

#[test]
fn default_argument_idiom() {
    // empty argument: the dead `else { w = $1 }` becomes `w =`, which must
    // not be parsed because the then-branch is taken.
    let d =
        draw("define b { if \"$1\"==\"\" then { w = 1 } else { w = $1 }\n box wid w ht 0.2 }\nb()");
    let Shape::Box { w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!((*w - 1.0).abs() < 1e-9, "w = {w}");
    // and with an argument supplied, the else-branch value is used
    let d2 = draw(
        "define b { if \"$1\"==\"\" then { w = 1 } else { w = $1 }\n box wid w ht 0.2 }\nb(2.5)",
    );
    let Shape::Box { w, .. } = &d2.shapes[0] else {
        panic!()
    };
    assert!((*w - 2.5).abs() < 1e-9, "w = {w}");
}

#[test]
fn last_ordinal() {
    let d = draw("box at 0,0\nbox at 2,0\narrow from 1st box.e to 2nd box.w");
    let Shape::Path { pts, .. } = &d.shapes[2] else {
        panic!()
    };
    // from first box east edge to second box west edge
    assert!(pts[0].x > 0.0 && pts.last().unwrap().x < 2.0);
}

#[test]
fn untyped_last_references_any_kind() {
    // `last.c` after a circle resolves to that circle (no `last circle`).
    let d = draw("circle rad 0.5 at (3,1)\n\"x\" at last.c");
    let Shape::Text { at, .. } = d.shapes.last().unwrap() else {
        panic!()
    };
    assert!((at.x - 3.0).abs() < 1e-9 && (at.y - 1.0).abs() < 1e-9);
}

#[test]
fn untyped_last_corner_after_box() {
    // `last.n` (north of the most recent object, whatever its kind).
    let d = draw("box wid 2 ht 1 at (0,0)\n\"y\" at last.n");
    let Shape::Text { at, .. } = d.shapes.last().unwrap() else {
        panic!()
    };
    assert!((at.x - 0.0).abs() < 1e-9 && (at.y - 0.5).abs() < 1e-9);
}

#[test]
fn untyped_nth_last_spans_kinds() {
    // `2nd last` counts across kinds: box, then circle -> 2nd last is the box.
    let d = draw("box at (0,0)\ncircle at (2,0)\n\"z\" at 2nd last.c");
    let Shape::Text { at, .. } = d.shapes.last().unwrap() else {
        panic!()
    };
    assert!((at.x - 0.0).abs() < 1e-9, "x = {}", at.x);
}

#[test]
fn typed_last_still_filters_by_kind() {
    // an explicit type keyword keeps filtering: `last box` skips the circle.
    let d = draw("box at (0,0)\ncircle at (2,0)\n\"w\" at last box.c");
    let Shape::Text { at, .. } = d.shapes.last().unwrap() else {
        panic!()
    };
    assert!((at.x - 0.0).abs() < 1e-9, "x = {}", at.x);
}

#[test]
fn untyped_last_with_no_object_errors() {
    assert!(eval(&parse("\"q\" at last.c").unwrap()).is_err());
}

#[test]
fn animation_words_are_contextual() {
    // dpic accepts every animation word as an ordinary variable or macro
    // name; so must rpic (the collision corpus, rpic-papers cola/tools).
    for w in [
        "animate", "after", "delay", "repeat", "yoyo", "ease", "along", "stagger", "out", "scroll",
        "into",
    ] {
        let ctl = crate::to_svg(&draw("zz = 2\nbox wid zz"));
        let var = crate::to_svg(&draw(&format!("{w} = 2\nbox wid {w}")));
        assert_eq!(var, ctl, "`{w}` as a variable");
        let ctl = crate::to_svg(&draw("define zz { box }\nzz"));
        let mac = crate::to_svg(&draw(&format!("define {w} {{ box }}\n{w}")));
        assert_eq!(mac, ctl, "`{w}` as a macro name");
    }
    // …and the statement still parses with every clause word in place.
    let d = draw(
        "B: box\nanimate B with \"pop\" for 0.4 after B delay 0.1 repeat 2 yoyo ease \"linear\" stagger 0.1 out",
    );
    assert_eq!(d.anims.len(), 1);
}

#[test]
fn optional_operand_keeps_dpic_reading_for_assigned_names() {
    // After `dashed` (and the other optional-operand attributes) dpic reads a
    // name as the operand and fails if it is undefined. An extension word that
    // has been assigned must therefore be the operand, not the attribute
    // (collision corpus, rpic-papers cola/tools); unassigned, it is the
    // attribute as before.
    for w in [
        "fit",
        "behind",
        "opacity",
        "gradient",
        "class",
        "link",
        "hatch",
        "crosshatch",
    ] {
        let ctl = crate::to_svg(&draw("zz = 0.3\nbox dashed zz"));
        let got = crate::to_svg(&draw(&format!("{w} = 0.3\nbox dashed {w}")));
        assert_eq!(got, ctl, "`{w}` assigned: operand reading");
    }
    // unassigned `fit` after `dashed` is still the attribute
    let a = crate::to_svg(&draw("box \"a\" dashed fit"));
    let b = crate::to_svg(&draw("box \"a\" fit dashed"));
    assert_eq!(a, b);
    // a `for` loop variable counts as assigned
    let ctl = crate::to_svg(&draw("for zz = 0.2 to 0.2 do { box dashed zz }"));
    let got = crate::to_svg(&draw("for fit = 0.2 to 0.2 do { box dashed fit }"));
    assert_eq!(got, ctl);
}

fn place<'a>(d: &'a Drawing, label: &str) -> &'a PlaceInfo {
    d.places
        .iter()
        .find(|p| p.label == label)
        .unwrap_or_else(|| panic!("no place {label}"))
}

fn assert_pt(got: Point, x: f64, y: f64) {
    assert!(
        (got.x - x).abs() < 1e-9 && (got.y - y).abs() < 1e-9,
        "got ({}, {}), want ({x}, {y})",
        got.x,
        got.y
    );
}

#[test]
fn named_places_are_exported_in_evaluation_order() {
    let d = draw(
        "A: box\nP: A.ne + (0.5, 0)\nQ: (1, 2)\nfor i = 1 to 2 do { R[i]: (i, 0) }\nP: (3, 3)",
    );
    let labels: Vec<&str> = d.places.iter().map(|p| p.label.as_str()).collect();
    // a redefinition and each loop iteration are their own entries
    assert_eq!(labels, ["P", "Q", "R[1]", "R[2]", "P"]);
    assert_pt(d.places[0].at, 1.25, 0.25);
    assert_pt(d.places[1].at, 1.0, 2.0);
    assert_pt(d.places[3].at, 2.0, 0.0);
    assert_pt(d.places[4].at, 3.0, 3.0);
    assert!(d.places.iter().all(|p| p.block.is_none()));
    // the span points at the label
    let s = d.places[1].span.as_ref().unwrap();
    assert_eq!((s.line, s.col, s.file.as_deref()), (3, 1, None));
    // labelled objects are not places
    assert!(d.places.iter().all(|p| p.label != "A"));
}

#[test]
fn named_places_follow_whole_picture_rescale() {
    // `.PS 3` doubles a 1.5in-wide picture; places move with the shapes
    let d = draw(".PS 3\nbox wid 1.5\nP: last box.ne\nQ: (0, 0)\n.PE");
    let Shape::Box { c, w, h, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(*w > 2.9, "w = {w}"); // scaled up (the bbox includes the stroke)
    assert_pt(place(&d, "P").at, c.x + w / 2.0, c.y + h / 2.0);
    assert_pt(place(&d, "Q").at, 0.0, 0.0);
    // maxpswid clamps the same way
    let d = draw("maxpswid = 1\nbox wid 2 ht 0.5\nP: last box.e");
    let Shape::Box { c, w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert!(*w < 1.0, "w = {w}");
    assert_pt(place(&d, "P").at, c.x + w / 2.0, c.y);
    // and a mid-picture `scale` change rescales what came before it
    let d = draw("box wid 1\nP: last box.e\nscale = 2\nQ: (1, 0)");
    let Shape::Box { c, w, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_pt(place(&d, "P").at, c.x + w / 2.0, c.y);
    assert_pt(place(&d, "Q").at, 0.5, 0.0);
}

#[test]
fn named_places_inside_blocks_are_absolute_and_attributed() {
    let d = draw(
        "box\nB: [ box \"x\"; P: last box.e; C: [ circle; Q: last circle.n ] ] with .w at (2, 0)\nR: B.P",
    );
    // B's inner box: its east edge, in absolute coordinates
    let inner_box = d
        .shapes
        .iter()
        .enumerate()
        .find_map(|(i, s)| match s {
            Shape::Box { c, w, .. } if d.shape_blocks[i].is_some() => Some((*c, *w)),
            _ => None,
        })
        .unwrap();
    let p = place(&d, "P");
    assert_pt(p.at, inner_box.0.x + inner_box.1 / 2.0, inner_box.0.y);
    // and the block-relative reference resolves to the same point
    assert_pt(place(&d, "R").at, p.at.x, p.at.y);
    assert!(place(&d, "R").block.is_none());
    // P belongs to B, Q to the inner block C (whose parent is B)
    let b = p.block.unwrap();
    assert_eq!(d.blocks[b].label.as_deref(), Some("B"));
    let c = place(&d, "Q").block.unwrap();
    assert_eq!(d.blocks[c].parent, Some(b));
    let Shape::Circle { c: cc, r, .. } = d.shapes[d.blocks[c].shapes.0] else {
        panic!()
    };
    assert_pt(place(&d, "Q").at, cc.x, cc.y + r);
    // evaluation order: P, Q (inside B), then R
    let labels: Vec<&str> = d.places.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels, ["P", "Q", "R"]);
}

#[test]
fn named_places_in_shapeless_block_fall_back_to_the_enclosing_one() {
    let d = draw("[ box; [ P: (1, 1) ] ]");
    let p = place(&d, "P");
    // the inner block draws nothing and gets no `blocks` entry
    assert_eq!(d.blocks.len(), 1);
    assert_eq!(p.block, Some(0));
    let d = draw("[ P: (1, 1) ]");
    assert!(d.blocks.is_empty());
    assert_eq!(place(&d, "P").block, None);
}

#[test]
fn troff_passthrough_lines_surface_on_the_drawing() {
    let src = ".PS\n.ft B\nA: box \"x\"\n.sp 0.3\narrow\n.\\\" note\ncircle\n.PE\n";
    let d = draw(src);
    let lines: Vec<(&str, u32)> = d
        .passthrough
        .iter()
        .map(|l| (l.text.as_str(), l.span.line))
        .collect();
    assert_eq!(lines, [(".ft B", 2), (".sp 0.3", 4), (".\\\" note", 6)]);
    // they never touch the picture: same shapes and byte-identical SVG as
    // the source without them
    let plain = ".PS\n\nA: box \"x\"\n\narrow\n\ncircle\n.PE\n";
    let p = draw(plain);
    assert!(p.passthrough.is_empty());
    assert_eq!(d.shapes, p.shapes);
    assert_eq!(crate::svg::to_svg(&d), crate::svg::to_svg(&p));
}

#[test]
fn macro_calls_keep_their_arguments_as_written() {
    // #425: `args` is normalized; `raw_args` is the author's spelling, with
    // where it sits — one per argument, index-aligned
    let d = draw("define r { [ box $1 ] }\nr(1e-9, \"a, b\")");
    let call = d.blocks[0].call.as_ref().unwrap();
    assert_eq!(call.args, ["0.000000001", "\"a, b\""]);
    let raw: Vec<(&str, u32, u32, u32, u32)> = call
        .raw_args
        .iter()
        .map(|a| {
            (
                a.text.as_str(),
                a.span.line,
                a.span.col,
                a.end_line,
                a.span.end_col,
            )
        })
        .collect();
    assert_eq!(raw, [("1e-9", 2, 3, 2, 7), ("\"a, b\"", 2, 9, 2, 15)]);
    assert!(call.raw_args.iter().all(|a| a.span.file.is_none()));
}

#[test]
fn raw_macro_arguments_span_continuations_and_empty_slots() {
    // an argument across a `\` continuation keeps it verbatim and ends on
    // the next line; an empty argument sits just past its comma; inner
    // spacing and nested parentheses survive
    let d = draw("define r { [ box ] }\nr( 2 * \\\n  3 ,, f( x,y ) )");
    let call = d.blocks[0].call.as_ref().unwrap();
    assert_eq!(call.args.len(), 3);
    let raw: Vec<(&str, u32, u32, u32, u32)> = call
        .raw_args
        .iter()
        .map(|a| {
            (
                a.text.as_str(),
                a.span.line,
                a.span.col,
                a.end_line,
                a.span.end_col,
            )
        })
        .collect();
    assert_eq!(
        raw,
        [
            ("2 * \\\n  3", 2, 4, 3, 4),
            ("", 3, 6, 3, 6),
            ("f( x,y )", 3, 8, 3, 16)
        ]
    );
    // no arguments, no raw arguments
    let d = draw("define r { [ box ] }\nr()\nr");
    assert!(
        d.blocks
            .iter()
            .all(|b| b.call.as_ref().unwrap().raw_args.is_empty())
    );
}

#[test]
fn raw_macro_arguments_name_the_outermost_call() {
    // nested calls inherit the outer call — raw arguments included
    let src = "define cell { [ box \"$1\" ] }\n\
               define pair { [ cell($1); cell($2) ] }\n\
               pair( 1.50 , b )";
    let d = draw(src);
    for b in &d.blocks {
        let call = b.call.as_ref().unwrap();
        let raw: Vec<&str> = call.raw_args.iter().map(|a| a.text.as_str()).collect();
        assert_eq!(
            (call.name.as_str(), raw.as_slice()),
            ("pair", &["1.50", "b"][..])
        );
    }
}

#[test]
fn raw_macro_arguments_in_an_include_name_the_include() {
    let dir = std::env::temp_dir().join(format!("rpic_rawargs_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("inc.pic"), "define m { [ box ] }\nm(0x10, 1e3)\n").unwrap();
    let pic = parse_in_dir("copy \"inc.pic\"", Some(dir.as_path())).unwrap();
    let d = eval(&pic).unwrap();
    let call = d.blocks[0].call.as_ref().unwrap();
    let raw: Vec<(&str, u32, u32, Option<&str>)> = call
        .raw_args
        .iter()
        .map(|a| {
            (
                a.text.as_str(),
                a.span.line,
                a.span.col,
                a.span.file.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        raw,
        [
            ("0x10", 2, 3, Some("inc.pic")),
            ("1e3", 2, 9, Some("inc.pic"))
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn troff_continuation_lines_join_their_passthrough_entry() {
    // #425: a column-1 `+` right after a passthrough line (or another `+`)
    // continues that request; the entry keeps the newlines and spans them
    let src = ".PS\n.ft B\n+ more\n+ still\nbox\n.sp\n+x\n.PE\n";
    let d = draw(src);
    let got: Vec<(&str, u32, u32, u32)> = d
        .passthrough
        .iter()
        .map(|l| (l.text.as_str(), l.span.line, l.end_line, l.span.end_col))
        .collect();
    assert_eq!(
        got,
        [(".ft B\n+ more\n+ still", 2, 4, 8), (".sp\n+x", 6, 7, 3)]
    );
    // drawing unaffected
    let plain = draw(".PS\n\n\n\nbox\n\n\n.PE\n");
    assert_eq!(d.shapes, plain.shapes);
    // a single-line entry ends where it starts
    let d = draw(".ft B\nbox");
    assert_eq!(d.passthrough[0].end_line, 1);
}

#[test]
fn a_plus_line_not_after_passthrough_is_still_an_error() {
    // only a continuation of a request joins it; elsewhere `+` in column 1
    // stays the parse error it always was (dpic errors on both)
    assert!(parse(".PS\nbox\n+ more\n.PE\n").is_err());
    assert!(parse(".ft B\n\n+ more\n").is_err());
    // an indented `+` after a request is not a continuation either
    assert!(parse(".ft B\n + more\n").is_err());
}

#[test]
fn re_lexed_text_does_not_grow_the_source_table() {
    // exec strings (a fresh one per iteration here) are never registered,
    // and a `copy` re-run in a loop re-registers nothing: the table holds
    // the user's input and the include, whatever the iteration count
    let dir = std::env::temp_dir().join(format!("rpic_srctable_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("inc.pic"), "circle rad 0.1\n").unwrap();
    let src = "for i = 1 to 200 do { exec sprintf(\"box wid %g\", i/100); copy \"inc.pic\" }";
    let pic = parse_in_dir(src, Some(dir.as_path())).unwrap();
    let d = eval(&pic).unwrap();
    assert_eq!(d.shapes.len(), 400);
    assert_eq!(pic.includes.sources.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- labelled flat macro calls (#425 item 3, DECISIONS E3) ----------------

const GLYPH: &str = "define glyph { gx = 1; box wid 0.5; T: circle rad 0.1; line right 0.5 }\n";

fn place_at(d: &Drawing, name: &str) -> (f64, f64) {
    let p = d.places.iter().rev().find(|p| p.label == name).unwrap();
    ((p.at.x * 1e9).round() / 1e9, (p.at.y * 1e9).round() / 1e9)
}

#[test]
fn labelled_flat_macro_names_the_group_it_draws() {
    let d = draw(&format!(
        "{GLYPH}X1: glyph()\nC: X1.c; N: X1.n; I: X1.T; S: X1.start; E: X1.end\n\
         D: (X1.wid, X1.ht); H: Here"
    ));
    // box 0..0.5, circle 0.5..0.7, line 0.7..1.2 — the union of the group
    assert_eq!(place_at(&d, "C"), (0.6, 0.0));
    assert_eq!(place_at(&d, "N"), (0.6, 0.25));
    assert_eq!(place_at(&d, "D"), (1.2, 0.5));
    // inner labels are members; start/end = first/last object's
    assert_eq!(place_at(&d, "I"), (0.6, 0.0));
    assert_eq!(place_at(&d, "S"), (0.0, 0.0));
    assert_eq!(place_at(&d, "E"), (1.2, 0.0));
    // the cursor moved exactly as for the unlabelled call
    assert_eq!(place_at(&d, "H"), (1.2, 0.0));
    // a scene block over the three shapes, with the call's provenance
    assert_eq!(d.blocks.len(), 1);
    let b = &d.blocks[0];
    assert_eq!(b.label.as_deref(), Some("X1"));
    assert_eq!(b.shapes, (0, 3));
    assert_eq!(b.parent, None);
    assert_eq!(b.call.as_ref().unwrap().name, "glyph");
    assert_eq!(b.span.as_ref().unwrap().line, 2);
    assert!(d.shape_blocks.iter().all(|&s| s == Some(0)));
    // a named place inside the expansion belongs to the group
    let d = draw("define g { gx = 1; box; P: Here }\nX1: g()");
    let p = d.places.iter().find(|p| p.label == "P").unwrap();
    assert_eq!(p.block, Some(0));
}

#[test]
fn labelling_a_flat_call_changes_no_geometry() {
    let body = "A: (0,0); B: (1,0)\nglyph()\nline up\nglyph()";
    let plain = draw(&format!("{GLYPH}{body}"));
    let labelled = draw(&format!(
        "{GLYPH}{}",
        body.replacen("glyph()", "X1: glyph()", 1)
            .replacen("\nglyph()", "\nX2: glyph()", 1)
    ));
    assert_eq!(plain.shapes, labelled.shapes);
    assert_eq!(crate::svg::to_svg(&plain), crate::svg::to_svg(&labelled));
    assert_eq!(labelled.blocks.len(), 2);
}

#[test]
fn labelled_group_is_invisible_to_last_and_ordinals() {
    // `last []` / `1st block` / untyped `last` still see only real objects
    let d = draw(
        "define g { gx = 1; [ box ]; circle }\nX1: g()\n\
         L: last.c; K: last [].c; F: 1st [].c",
    );
    assert_eq!(place_at(&d, "L"), (1.0, 0.0));
    assert_eq!(place_at(&d, "K"), (0.375, 0.0));
    assert_eq!(place_at(&d, "F"), (0.375, 0.0));
    // the real block is a child of the group in the scene table
    assert_eq!(d.blocks.len(), 2);
    assert_eq!(d.blocks[0].label, None);
    assert_eq!(d.blocks[0].parent, Some(1));
    assert_eq!(d.blocks[1].label.as_deref(), Some("X1"));
}

#[test]
fn block_bodied_macro_label_is_unchanged() {
    // a `[ ]`-bodied macro already yields a block: the label takes it the
    // classic way, no synthetic group
    let d = draw("define bm {[ box; T: circle ]}\nX1: bm()\nI: X1.T");
    assert_eq!(d.blocks.len(), 1);
    assert_eq!(d.blocks[0].label.as_deref(), Some("X1"));
    assert_eq!(place_at(&d, "I"), (1.0, 0.0));
}

#[test]
fn labelled_call_that_draws_nothing_is_an_error() {
    let e = eval(&parse("define setup { q = 1; R: (1,1) }\nX1: setup()").unwrap())
        .err()
        .unwrap();
    assert_eq!(e.msg, "label `X1` on a macro that draws nothing");
    let info = e.info.unwrap();
    assert_eq!(info.kind, "label_on_empty_call");
    assert_eq!((info.line, info.col), (Some(2), Some(1)));
    assert!(info.hint.unwrap().contains("`setup`"));
    // an empty body too
    assert!(eval(&parse("define nil { }\nX1: nil()").unwrap()).is_err());
}

#[test]
fn labelled_calls_nest_in_blocks_loops_and_groups() {
    let d = draw(&format!(
        "{GLYPH}define pair {{ P1: glyph(); P2: glyph() }}\n\
         W: [ Q: pair() ]\nI: W.Q.P2.T\n\
         for i = 1 to 2 do {{ Y[i]: glyph() }}\nJ: Y[2].T"
    ));
    assert_eq!(place_at(&d, "I"), (1.8, 0.0));
    assert_eq!(place_at(&d, "J"), (4.2, 0.0));
    // W, then inside it Q with P1, P2; then Y[1], Y[2]
    let labels: Vec<_> = d.blocks.iter().map(|b| b.label.clone()).collect();
    let names = ["P1", "P2", "Q", "W", "Y[1]", "Y[2]"];
    for n in names {
        assert!(labels.contains(&Some(n.to_string())), "{n}: {labels:?}");
    }
    let idx = |n: &str| labels.iter().position(|l| l.as_deref() == Some(n));
    assert_eq!(d.blocks[idx("P1").unwrap()].parent, idx("Q"));
    assert_eq!(d.blocks[idx("Q").unwrap()].parent, idx("W"));
    assert_eq!(d.blocks[idx("Y[2]").unwrap()].parent, None);
}

/// Evaluate `src` and hand back the evaluator state (for bookkeeping checks).
fn state_after(src: &str) -> State {
    let pic = parse(src).unwrap();
    let mut st = State::new();
    st.macros = pic.macros.clone();
    st.includes = pic.includes.clone();
    st.eval_stmts(&pic.stmts).unwrap();
    st
}

/// `g1` … `g<depth>`: each level binds `k` labels of its own and calls the
/// level below under the label `G`.
fn nested_group_macros(depth: usize, k: usize) -> String {
    let mut src = String::new();
    for level in 1..=depth {
        let mut body = format!("q{level} = 1; ");
        if level > 1 {
            body.push_str(&format!("G: g{}(); ", level - 1));
        }
        for j in 0..k {
            body.push_str(&format!("L{level}x{j}: box wid 0.1; "));
        }
        src.push_str(&format!("define g{level} {{ {body}}}\n"));
    }
    src
}

#[test]
fn labelled_group_members_are_direct_and_by_index() {
    // members are the labels the call itself bound, as indices — a nested
    // call's labels belong to that call only, like `[ ]` blocks
    let (depth, k) = (8, 5);
    let st = state_after(&format!("{}H: g{depth}()", nested_group_macros(depth, k)));
    let mut pl = &st.placed[st.labels["H"]];
    for level in (1..=depth).rev() {
        assert!(pl.synthetic && pl.members.is_empty());
        let own = if level > 1 { k + 1 } else { k };
        assert_eq!(pl.group_members.len(), own, "level {level}");
        assert!(
            pl.group_members
                .iter()
                .all(|(n, _)| n == "G" || n.starts_with(&format!("L{level}x")))
        );
        if level > 1 {
            let g = pl.group_members.iter().find(|(n, _)| n == "G").unwrap().1;
            pl = &st.placed[g];
        }
    }
    // reachable through the chain, not flattened into the outer group
    let d = draw(&format!(
        "{}H: g3()\nA: H.G.G.L1x0.c; B: H.L3x0.c",
        nested_group_macros(3, 2)
    ));
    assert_eq!(d.places.len(), 2);
    let e = eval(
        &parse(&format!(
            "{}H: g3()\nA: H.L1x0.c",
            nested_group_macros(3, 2)
        ))
        .unwrap(),
    )
    .err()
    .unwrap();
    assert!(e.msg.contains("no sub-label `L1x0`"), "{e}");
}

#[test]
fn nested_labelled_groups_stay_linear() {
    // security review of #441: members used to be deep copies of every
    // label bound below, re-copied at each level, plus a clone of the label
    // map per call. Depth 8 × 40 labels per level, the whole tree 25 times
    // in a loop and once inside a block (detached across the boundary).
    let (depth, k) = (8, 40);
    let src = format!(
        "{}for i = 1 to 25 do {{ T[i]: g{depth}() }}\nW: [ H: g{depth}() ]\n\
         A: W.H.G.G.G.G.G.G.G.L1x0.c; B: T[25].G.L7x3.c",
        nested_group_macros(depth, k)
    );
    let t = std::time::Instant::now();
    let st = state_after(&src);
    let elapsed = t.elapsed();
    // 26 trees × 8 levels × 40 boxes
    assert_eq!(st.shapes.len(), 26 * depth * k);
    assert_eq!(st.groups, 26 * depth);
    // index members only: one entry per direct label, nothing deep-copied
    let total: usize = st.placed.iter().map(|p| p.group_members.len()).sum();
    assert_eq!(total, 25 * (depth * k + depth - 1));
    assert!(elapsed.as_secs() < 10, "took {elapsed:?}");
}

#[test]
fn labelled_groups_count_toward_the_shape_budget() {
    let pic = parse("define g { q = 1; box }\nfor i = 1 to 3 do { X[i]: g() }").unwrap();
    let limits = |max_shapes| EvalLimits {
        max_shapes,
        ..Default::default()
    };
    // 3 boxes + 3 groups
    assert!(eval_with_limits(&pic, limits(6)).is_ok());
    let e = eval_with_limits(&pic, limits(5)).unwrap_err();
    assert!(
        e.msg
            .contains("drawing exceeded 5 shapes (labelled macro calls count"),
        "{e}"
    );
}

#[test]
fn labelled_call_body_may_end_in_a_bare_direction() {
    // review of #441: `up` right before the group's end is a direction
    // change, exactly as in the unlabelled call (nested too)
    for d in ["up", "down", "left", "right"] {
        let defs = format!("define m {{ x = 1; box; {d} }}\ndefine n {{ y = 1; G: m() }}\n");
        let plain = draw(&format!("{defs}m()\nbox\nn()\nbox"));
        let labelled = draw(&format!("{defs}X: m()\nbox\nH: n()\nbox\nP: H.G.c"));
        assert_eq!(plain.shapes, labelled.shapes, "{d}");
        assert_eq!(labelled.blocks.len(), 3, "{d}");
    }
}

#[test]
fn labelled_call_body_may_start_with_any_statement_form() {
    // review of #441: the group rule is the parser's own dispatch, not a
    // keyword list — rpic statements (`canvas`, `animate`, `class`, `link`,
    // `draggable`, `%` comments) and env-var assignments start groups too
    for first in [
        "canvas from (0,0) to (3,3)",
        "margin = 0.5",
        "animate last box with \"fade\"",
        "class last box \"hot\"",
        "link last box \"https://rpic.dev\"",
        "draggable last box",
        "% a comment",
    ] {
        let defs = format!("define m {{ {first}\nbox }}\n");
        let plain = draw(&format!("box\n{defs}m()"));
        let d = draw(&format!("box\n{defs}X: m()\nC: X.c"));
        assert_eq!(plain.shapes, d.shapes, "{first}");
        assert_eq!(place_at(&d, "C"), (1.125, 0.0), "{first}");
    }
}

#[test]
fn linear_objects_are_placed_by_a_corner() {
    // #497 (values from dpic 2025.08.01): `with .corner at P` translates the
    // whole path; a bare `at P` is `with .c`.
    let d = draw(
        "L: line from (1,1) right 1\n\
         S: line up 1 with .n at L.e\n\
         A: S.start\n\
         T: line right 1 with .c at (0,0)\n\
         B: T.start\n\
         U: line down 1 right 1 with .start at (5,5)\n\
         C: U.end\n\
         V: line right 1 up 1 at (5,5)\n\
         D: V.start\n\
         W: line right 1 then up 1 with .ne at (5,5)\n\
         E: W.start\n\
         X: line from (0,0) to (1,0) with .c at (5,5)\n\
         F: X.start\n\
         Y: spline right 1 then up 1 with .start at (5,5)\n\
         G: Y.end\n\
         Z: move right 1 with .e at (5,5)\n\
         H: Z.start",
    );
    assert_eq!(place_at(&d, "A"), (2.0, 0.0));
    assert_eq!(place_at(&d, "B"), (-0.5, 0.0));
    assert_eq!(place_at(&d, "C"), (6.0, 4.0));
    assert_eq!(place_at(&d, "D"), (4.5, 4.5));
    assert_eq!(place_at(&d, "E"), (4.0, 4.0));
    assert_eq!(place_at(&d, "F"), (4.5, 5.0));
    assert_eq!(place_at(&d, "G"), (6.0, 6.0));
    assert_eq!(place_at(&d, "H"), (4.0, 5.0));

    // the pen ends at the translated end, and `chop` applies after placement
    let d = draw(
        "L: arrow right 1 with .end at (5,5) chop 0.1\nA: L.start\nB: L.end\n\
         line right 1 with .c at (5,5); box\nC: last box.w",
    );
    assert_eq!(place_at(&d, "A"), (4.1, 5.0));
    assert_eq!(place_at(&d, "B"), (4.9, 5.0));
    assert_eq!(place_at(&d, "C"), (5.5, 5.0));
}

#[test]
fn then_after_to_adds_no_vertex() {
    // #492: `to P then to Q` is `to P to Q` (dpic); the repeated vertex made
    // a spline pass through P with a corner.
    let a = draw("spline from (0,0) to (1,1) then to (2,0) then to (3,1)");
    let b = draw("spline from (0,0) to (1,1) to (2,0) to (3,1)");
    assert_eq!(a.shapes, b.shapes);
    let Shape::Spline { pts, .. } = &a.shapes[0] else {
        panic!()
    };
    assert_eq!(pts.len(), 4);
    let a = draw("line from (0,0) to (1,1) then to (2,0)");
    let Shape::Path { pts, .. } = &a.shapes[0] else {
        panic!()
    };
    assert_eq!(pts.len(), 3);
    // a direction after `then` still starts a new segment
    let a = draw("line right 1 then up 1 then to (5,5)");
    let Shape::Path { pts, .. } = &a.shapes[0] else {
        panic!()
    };
    assert_eq!(pts.len(), 4);
    // a zero-length segment that was asked for keeps its vertex (dpic): the
    // repeated control point is how a spline is given a corner
    let a = draw("spline right 1 then up 1 then up 0 then right 1");
    let Shape::Spline { pts, .. } = &a.shapes[0] else {
        panic!()
    };
    assert_eq!(pts.len(), 5);
    assert_eq!(pts[2], pts[3]);
    let a = draw("spline from (0,0) to (1,1) then up 0 then to (2,0)");
    let Shape::Spline { pts, .. } = &a.shapes[0] else {
        panic!()
    };
    assert_eq!(pts.len(), 4);
}

#[test]
fn leading_then_is_a_default_segment() {
    // #500, values from dpic: an empty first segment is the default move
    let pts_of = |src: &str| match &draw(src).shapes[0] {
        Shape::Path { pts, .. } | Shape::Spline { pts, .. } => {
            pts.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>()
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(
        pts_of("line then right 1 then up 1"),
        [(0.0, 0.0), (0.5, 0.0), (1.5, 0.0), (1.5, 1.0)]
    );
    assert_eq!(
        pts_of("line from (0,0) then to (1,1)"),
        [(0.0, 0.0), (0.5, 0.0), (1.0, 1.0)]
    );
    assert_eq!(
        pts_of("up; line then right 1"),
        [(0.0, 0.0), (0.0, 0.5), (1.0, 0.5)]
    );
    assert_eq!(
        pts_of("linewid = 1; line then up 1"),
        [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]
    );
    assert_eq!(pts_of("spline then right 1 then up 1").len(), 4);
    // not leading: `to P then then to Q` repeats P once
    assert_eq!(
        pts_of("line from (0,0) to (1,1) then then to (2,0)"),
        [(0.0, 0.0), (1.0, 1.0), (1.0, 1.0), (2.0, 0.0)]
    );
}

#[test]
fn print_accepts_a_position() {
    // #495: dpic prints a position as `(x,y)`
    let d = draw(
        "A:(0.5,2)\nB: box\nprint A\nprint B.ne\nprint (1,2)+(3,4)\n\
         print 0.5 between A and B.c\nprint A.x\nprint (1+2)*3\nprint Here\nprint B",
    );
    assert_eq!(
        d.diagnostics,
        [
            "(0.5,2)",
            "(0.75,0.25)",
            "(4,6)",
            "(0.4375,1)",
            "0.5",
            "9",
            "(0.75,0)",
            "(0.375,0)"
        ]
    );
    // a capitalised variable is still a number
    let d = draw("Total = 3\nprint Total");
    assert_eq!(d.diagnostics, ["3"]);
    // ... also when the assignment is out of the parser's sight: only the
    // run knows whether a name is a variable or a label
    let d = draw("flag = 1\nif flag then { Total = 3 }\nprint Total\nprint Total+1");
    assert_eq!(d.diagnostics, ["3", "4"]);
    let d = draw("for i = 1 to 2 do { T[i] = i*2; print T[i] }");
    assert_eq!(d.diagnostics, ["2", "4"]);
    // position arithmetic on labels (values from dpic)
    let d = draw("A:(1,2); B:(3,4)\nprint A+B\nprint A/2\nprint A-B");
    assert_eq!(d.diagnostics, ["(4,6)", "(0.5,1)", "(-2,-2)"]);
    // neither a variable nor a label: the scalar error, as before
    let e = eval(&parse("print Nope").unwrap()).unwrap_err();
    assert!(e.to_string().contains("variable not found"), "{e}");
    // subscripted labels and subscripted variables
    let d = draw("for k = 1 to 3 do { P[k]: (k,k*k) }\nx[2] = 7\nprint P[3]\nprint x[2]");
    assert_eq!(d.diagnostics, ["(3,9)", "7"]);
}

// ---- review of 2026-12: every value below is dpic's (2025.08.01) ---------

fn printed(src: &str) -> Vec<String> {
    draw(src).diagnostics
}

#[test]
fn print_decides_scalar_or_position_before_evaluating() {
    // the subscript's assignment ran twice when both readings were tried
    assert_eq!(
        printed("i = 0\nA[1]: (1,1)\nA[2]: (2,2)\nprint A[(i=i+1)]\nprint i"),
        ["(1,1)", "1"]
    );
    assert_eq!(
        printed("Total = 3\nprint Total\nA: (1,2)\nB: (3,4)\nprint A+B\nprint A"),
        ["3", "(4,6)", "(1,2)"]
    );
}

#[test]
fn print_shows_positions_in_user_units() {
    assert_eq!(
        printed("scale = 2\nA: (4,6)\nprint A\nprint A.x\nprint (4,6)"),
        ["(4,6)", "4", "(4,6)"]
    );
}

#[test]
fn placement_on_a_path_belongs_to_its_last_segment() {
    let start = |src: &str| printed(&format!("{src}\nprint last line.start"));
    // before a `then` it places nothing
    assert_eq!(
        start("line right 1 with .end at (5,5) then up 1"),
        ["(0,0)"]
    );
    assert_eq!(start("line right 1 at (5,5) then up 1"), ["(0,0)"]);
    // in the last segment it moves the whole path
    assert_eq!(
        start("line right 1 then up 1 with .end at (5,5)"),
        ["(4,4)"]
    );
    assert_eq!(start("line right 1 then up 1 at (5,5)"), ["(4.5,4.5)"]);
    // the last of several counts
    assert_eq!(
        start("line right 1 with .w at (1,1) with .e at (4,4)"),
        ["(3,4)"]
    );
    assert_eq!(start("line at (1,1) at (4,4)"), ["(3.75,4)"]);
    // and it is read where it stands
    assert_eq!(
        printed("i = 1\nline at (i,0) right (i=2)\nprint Here"),
        ["(2,0)"]
    );
}

#[test]
fn zero_length_last_segment_is_kept_after_then() {
    // the chop falls on the empty segment, not on the one before it
    assert_eq!(
        printed("line to (1,0) then up 0 chop .1\nprint Here.x"),
        ["1"]
    );
}

#[test]
fn same_works_on_either_side_of_then() {
    assert_eq!(
        printed("line right 2\nline same then up 1\nprint Here"),
        ["(4,1)"]
    );
    assert_eq!(
        printed("line right 2; line then same\nprint Here"),
        ["(4.5,0)"]
    );
}

#[test]
fn a_label_reaches_its_macro_call_across_a_newline() {
    assert_eq!(
        printed("define m { box; circle }\nA:\nm()\nprint A.e.x"),
        ["0.75"]
    );
    // a macro that expands to nothing leaves the label to the next object
    assert_eq!(printed("define m { }\nA:\nm\nbox\nprint A.x"), ["0.375"]);
}

#[test]
fn a_later_plain_arrow_drops_the_head_type() {
    let notched = |src: &str| match &draw(src).shapes[0] {
        Shape::Path { style, .. } => style.arrow_notched,
        other => panic!("{other:?}"),
    };
    assert!(notched("line -> 3 right 1"));
    assert!(!notched("line -> 3 -> right 1"));
}

#[test]
fn wid_and_ht_size_the_heads_of_a_line() {
    let head = |src: &str| match &draw(src).shapes[0] {
        Shape::Path { style, .. } => (style.arrow_wid, style.arrow_ht),
        other => panic!("{other:?}"),
    };
    assert_eq!(head("arrow right 1 wid .2 ht .3"), (0.2, 0.3));
    // zero is no size: the default stays
    assert_eq!(head("arrow right 1 ht 0"), (0.05, 0.1));
}

#[test]
fn long_position_chains_are_refused_not_overflowed() {
    let src = format!("print Here{}", "+Here".repeat(10_000));
    assert!(parse(&src).is_err());
}

#[test]
fn subscripts_round_to_the_nearest_integer_like_dpic() {
    // dpic oracle: d[1.4] is d[1], d[1.5] is d[2], d[0.5] is d[1],
    // d[-1.5] is d[-2]; an assignment rounds the same way, and so do
    // labels and each index of a multiple subscript.
    let d = draw(
        "d[1] = 5; d[2] = 7; i = 2.5; d[i] = 9; d[-1.5] = 4; d[-0.4] = 6\n\
         h[1,2] = 3\n\
         A[1]: box\n\
         print sprintf(\"%g %g %g %g %g\", d[1.4], d[1.5], d[2.49], d[0.5], d[3])\n\
         print sprintf(\"%g %g %g %g\", d[2], d[-2], d[0], h[1.2,1.6])\n\
         print A[0.6].wid",
    );
    assert_eq!(d.diagnostics, ["5 7 7 5 9", "7 4 6 3", "0.75"]);
    let e = crate::compile("d[1] = 5; print d[-0.5]").unwrap_err();
    assert!(e.to_string().contains("d[-1]"), "{e}");
}

#[test]
fn text_outside_ps_pe_is_not_read_like_dpic() {
    // dpic reads nothing outside `.PS` … `.PE`: Circuit_macros' Ball.m4 is
    // a whole LaTeX document around the picture, and that text does not
    // even lex as pic.
    let src = "% m4 pgf.m4 Ball.m4 | dpic -g\n\\documentclass{article}\n\\begin{document}\n\
               .PS\nbox\n.PE\n\\end{document}\n";
    let d = draw(src);
    assert_eq!(d.shapes.len(), 1);
    // said once, at the first line that is more than a comment
    assert_eq!(d.notes.len(), 1);
    assert_eq!(d.notes[0].kind, "skipped_preamble");
    assert_eq!(d.notes[0].line, Some(2));
    // comments alone are not worth a note
    assert!(draw("% usage\n# note\n\n.PS\nbox\n.PE\n").notes.is_empty());
    // an error inside the picture still reports its own line
    let e = crate::compile("% a | b\n.PS\nbox wid\n.PE\n").unwrap_err();
    assert!(e.to_string().contains("3:"), "{e}");
    // a `define` before `.PS` is not read either (dpic), and says so
    let e = crate::compile("define two { box; circle }\n.PS\ntwo\n.PE\n").unwrap_err();
    assert!(e.to_string().contains("two"), "{e}");
    // between two pictures nothing is read; both pictures are
    let d = draw(".PS\nbox\n.PE\nprose here\n.PS\ncircle\n.PE\n");
    assert_eq!(d.shapes.len(), 2);
    // no `.PS` at all: the whole source is the picture
    assert_eq!(draw("define two { box; circle }\ntwo\n").shapes.len(), 2);
}

#[test]
fn a_block_scaled_grows_its_geometry_like_dpic() {
    // dpic oracle for every number here. Sizes, positions, inner labels and
    // nested blocks scale; arrowheads, dashes and text size do not.
    let d = draw(
        "Q: [ box wid 1 ht 0.5 at (3,3); T: \"txt\" at (4,3) ] scaled 2 with .sw at (10,10)\n\
         print Q.sw; print Q.ne; print Q.T\n\
         R: [ box wid 1 ht 0.5; [ circle rad 0.5 ] scaled 2 ] scaled 3\n\
         print R.wid\n\
         C: [ box wid 1 ht 0.5 ] scaled 0.5 with .nw at (0,0)\n\
         print C.wid; print C.n.x",
    );
    assert_eq!(
        d.diagnostics,
        ["(10,10)", "(13,11)", "(13,10.5)", "9", "0.5", "0.25"]
    );
    let plain = draw("[ arrow right 1 dashed ]");
    let big = draw("[ arrow right 1 dashed ] scaled 3");
    let style = |d: &Drawing| match &d.shapes[0] {
        Shape::Path { style, pts, .. } => (style.clone(), pts.clone()),
        other => panic!("{other:?}"),
    };
    let ((s1, p1), (s3, p3)) = (style(&plain), style(&big));
    assert_eq!(
        (s1.arrow_ht, s1.arrow_wid, &s1.dash),
        (s3.arrow_ht, s3.arrow_wid, &s3.dash)
    );
    let len = |p: &[Point]| (p[1].x - p[0].x).abs();
    assert!((len(&p3) - 3.0 * len(&p1)).abs() < 1e-9);
}

#[test]
fn a_block_starts_in_the_current_direction() {
    // dpic oracle (reported by Dwight Aplevich): `up; [line]` draws a
    // vertical line. Nested blocks inherit too; a direction set inside a
    // block stays inside.
    let d = draw(
        "up\nA: [line; box wid .2 ht .3]\nprint A.wid; print A.ht\n\
         B: [left; line]\nprint B.wid\nline\nprint last line.end.x - last line.start.x\n\
         down\nC: [ [ [arrow] ] ]\nprint C.ht",
    );
    assert_eq!(d.diagnostics, ["0.2", "0.8", "0.5", "0", "0.5"]);
}

#[test]
fn a_zero_line_thickness_is_kept_like_dpic() {
    // dpic oracle: `linethick = 0` and `thick 0` write stroke-width="0";
    // a negative thickness means the default.
    let thick = |src: &str| match &draw(src).shapes[0] {
        Shape::Path { style, .. } | Shape::Box { style, .. } => style.thick,
        other => panic!("{other:?}"),
    };
    assert_eq!(thick("linethick = 0; line"), Some(0.0));
    assert_eq!(thick("box thick 0"), Some(0.0));
    assert_eq!(thick("linethick = -1; line"), None);
    let svg = crate::to_svg(&draw("linethick = 0; line; box dashed"));
    assert_eq!(svg.matches("stroke-width=\"0\"").count(), 2, "{svg}");
    let svg = crate::to_svg(&draw("linethick = -1; line"));
    assert!(svg.contains("stroke-width=\"1.066667\""), "{svg}");
}

#[test]
fn a_for_loop_counts_with_its_variable_like_dpic() {
    // dpic oracle for every line. The variable is the counter: assigned
    // before the first test, read back after the body, left at the first
    // value that fails the test. The test is exact (no tolerance).
    let out = |src: &str| draw(src).diagnostics.join(" ");
    assert_eq!(out("for x = 1 to 3 do { }; print x"), "4");
    assert_eq!(out("for x = 3 to 1 by -1 do { }; print x"), "0");
    assert_eq!(out("for x = 1 to 8 by *2 do { }; print x"), "16");
    assert_eq!(out("for x = 5 to 1 do { }; print x"), "5");
    assert_eq!(out("for i[2] = 1 to 2 do { }; print i[2]"), "3");
    assert_eq!(
        out("n = 0; for x = 1 to 10 do { x += 1; n += 1 }; print n; print x"),
        "5 11"
    );
    assert_eq!(
        out("n = 0; for x = 0 to 0.3 by 0.1 do { n += 1 }; print n"),
        "3"
    );
    assert_eq!(
        out("n = 0; for x = 0 to 0.7 by 0.1 do { n += 1 }; print n"),
        "8"
    );
    // dpictools' `loop` keeps a `for … = 0 to 1` turning from its body
    assert_eq!(
        out(
            "n = 0; i = 1\nfor k = 0 to 1 do { if i <= 5 then { k = 0; n += i; i += 1 } else { k = 1 } }\nprint n"
        ),
        "15"
    );
}

#[test]
fn an_assignment_in_a_block_makes_the_name_the_blocks_own() {
    // dpic oracle. `x += 1` in a block reaches the outer `x` — until the
    // block assigns `x` itself (`x = …`, `for x = …`); what was already
    // given to the outer `x` stays.
    let out = |src: &str| draw(src).diagnostics.join(" ");
    assert_eq!(out("lo = 1; [ lo += 1; print lo ]; print lo"), "2 2");
    assert_eq!(out("[ lo = 1; [ lo = 5; lo += 1 ]; print lo ]"), "1");
    assert_eq!(
        out("lo = 1; [ lo += 1; lo = 9; lo += 1; print lo ]; print lo"),
        "10 2"
    );
    assert_eq!(
        out("x = 1; [ for x = 1 to 3 do { }; x += 10; print x ]; print x"),
        "14 1"
    );
    assert_eq!(out("x = 1; [ x = 5; [ x += 1 ]; print x ]; print x"), "6 1");
}

#[test]
fn a_bare_pair_may_open_with_a_parenthesis_like_dpic() {
    // dpic oracle. Circuit_macros' exp.m4 writes projected points this way.
    let out = |src: &str| draw(src).diagnostics.join(" ");
    assert_eq!(out("line to (1), 2; print last line.end"), "(1,2)");
    assert_eq!(out("line to (1+2), (3); print last line.end"), "(3,3)");
    assert_eq!(
        out("line to ((1)*(2))+(3), 4; print last line.end"),
        "(5,4)"
    );
    assert_eq!(out("A: (1)+(2), 4; print A"), "(3,4)");
    assert_eq!(
        out("B: (1,1); line to (B.x)+1, (B.y); print last line.end"),
        "(2,1)"
    );
    // the parenthesised forms keep their reading
    assert_eq!(out("line to (1,2)+(3,4); print last line.end"), "(4,6)");
    // and a real mistake keeps its first error
    let e = crate::compile("line to (1+").unwrap_err();
    assert!(e.to_string().contains("expected an expression"), "{e}");
}

#[test]
fn a_name_written_against_an_argument_is_one_name_like_dpic() {
    // dpic oracle: macro substitution is textual, so `x_$1` with `$1` = `a`
    // is the name `x_a` (dpictools.pic's `bisect` names its variables so).
    let out = |src: &str| draw(src).diagnostics.join(" ");
    assert_eq!(out("define g { x_$1 = 5; print x_$1 }\ng(a)"), "5");
    assert_eq!(out("define g { $1_max = 7; print $1_max }\ng(lo)"), "7");
    assert_eq!(out("define g { v_$1_$2 = 3; print v_$1_$2 }\ng(a,b)"), "3");
    assert_eq!(out("define g { Q_$1: (1,2); print Q_$1.y }\ng(n)"), "2");
    // the argument may be a macro's own name without being called
    assert_eq!(
        out("define f { $2 = $1 + 1 }\ndefine g { x_m_$1 = 5; $1(x_m_$1, y_$1) }\ng(f); print y_f"),
        "6"
    );
    // an expression argument is read as the text says: x_a + b
    assert_eq!(
        out("define g { print x_$1 }\nx_a = 2; b = 10; g(a+b)"),
        "12"
    );
    // an argument standing apart is untouched
    assert_eq!(
        out("define g { box wid $1 ht $2 }\ng(1,2); print last box.wid"),
        "1"
    );
}

#[test]
fn a_justified_text_object_moves_with_its_text_like_dpic() {
    // dpic oracle for every value. `ljust`/`rjust`/`above`/`below` move the
    // text object itself by half its box plus `textoffset`; its centre, the
    // place a label names and the current position follow. The last
    // justification of each axis decides.
    let out = |src: &str| {
        draw(src)
            .diagnostics
            .iter()
            .map(|l| {
                l.trim_matches(|c| c == '(' || c == ')')
                    .split(',')
                    .map(|n| format!("{:.4}", n.parse::<f64>().unwrap()))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(out("P: \"x\" at (1,1); print P"), "1.0000,1.0000");
    assert_eq!(
        out("P: \"x\" at (1,1) ljust above; print P; print Here"),
        "1.0278,1.0782 1.0278,1.0782"
    );
    assert_eq!(
        out("P: \"x\" at (1,1) rjust below; print P"),
        "0.9722,0.9218"
    );
    assert_eq!(
        out("P: \"x\" ljust \"y\" rjust at (1,1); print P"),
        "0.9722,1.0000"
    );
    assert_eq!(
        out("P: \"x\" \"y\" above at (1,1); print P"),
        "1.0000,1.1546"
    );
    assert_eq!(
        out("textoffset = 0.1; P: \"x\" ljust below at (1,1); print P"),
        "1.1000,0.8496"
    );
    assert_eq!(
        out("P: \"x\" wid 1 ht 0.5 ljust above at (1,1); print P; print P.w"),
        "1.5278,1.2778 1.0278,1.2778"
    );
    // a flowing text is centred on the current position
    assert_eq!(out("up; \"a\"; \"b\"; print Here"), "0.0000,0.1008");
    assert_eq!(
        out("box; \"a\" wid 1; print last \"\".c; print Here"),
        "0.7500,0.0000 1.2500,0.0000"
    );
}

#[test]
fn an_arc_drawn_to_a_point_keeps_the_direction_like_dpic() {
    // dpic oracle: only a free arc turns the direction; the next `arc from
    // A to B` then picks its centre by that direction (Circuit_macros'
    // Ball.m4 draws the angle β after another arc).
    let step = |src: &str| {
        let d = draw(&format!(
            "{src}\nline\nprint last line.end.x - last line.start.x\nprint last line.end.y - last line.start.y"
        ));
        d.diagnostics.join(" ")
    };
    assert_eq!(step("arc"), "0 0.5");
    assert_eq!(step("arc cw"), "0 -0.5");
    assert_eq!(step("arc to (1,1)"), "0.5 0");
    assert_eq!(step("arc ccw from (0,0) to (-1,-1)"), "0.5 0");
    assert_eq!(step("up; arc cw to (1,1)"), "0 0.5");
    assert_eq!(step("arc up to (1,1)"), "0 0.5");
    let c = |src: &str| match draw(src).shapes.last().unwrap() {
        Shape::Arc { c, .. } => (c.x, c.y),
        other => panic!("{other:?}"),
    };
    let (x, _) = c("arc ccw rad .1 from (0,0) to (.1,.1)\narc ccw from (0.3,0.4) to (0.31,0.55)");
    assert!((x - 0.542904).abs() < 1e-5, "{x}");
    let (x, _) = c("arc\narc ccw from (0.3,0.4) to (0.31,0.55)");
    assert!((x - 0.067096).abs() < 1e-5, "{x}");
}

#[test]
fn justified_text_says_which_point_of_an_object_at_names_like_dpic() {
    // dpic oracle for every value: `box "x" ljust at P` has its WEST side
    // at P, `above` its south, a pair the corner. `with .c at P` and a box
    // with no `at` are not affected; `center` re-centres the ink only.
    let out = |src: &str| draw(src).diagnostics.join(" ");
    assert_eq!(out("B: box \"x\" at (1,1); print B"), "(1,1)");
    assert_eq!(
        out("B: box \"x\" ljust at (1,1); print B; print B.w"),
        "(1.375,1) (1,1)"
    );
    assert_eq!(out("B: box \"x\" above at (1,1); print B"), "(1,1.25)");
    assert_eq!(
        out("B: box \"x\" ljust above at (1,1); print B; print Here"),
        "(1.375,1.25) (1.75,1.25)"
    );
    assert_eq!(
        out("B: box \"x\" rjust below at (1,1); print B"),
        "(0.625,0.75)"
    );
    assert_eq!(
        out("B: box \"a\" ljust \"b\" rjust at (1,1); print B"),
        "(0.625,1)"
    );
    assert_eq!(
        out("B: box wid 2 ht 1 \"x\" ljust at (1,1); print B"),
        "(2,1)"
    );
    assert_eq!(
        out("B: box \"x\" ljust center at (1,1); print B"),
        "(1.375,1)"
    );
    assert_eq!(out("B: box \"x\" ljust with .c at (1,1); print B"), "(1,1)");
    assert_eq!(out("B: box \"x\" ljust; print B"), "(0.375,0)");
    assert_eq!(out("C: circle \"x\" ljust at (1,1); print C"), "(1.25,1)");
    assert_eq!(
        out("E: ellipse \"x\" ljust below at (1,1); print E"),
        "(1.265165,0.823223)"
    );
    assert_eq!(out("B: [box] \"x\" ljust at (1,1); print B"), "(1.375,1)");
    // the justification of a text INSIDE a block is the inner box's affair
    assert_eq!(out("B: [box \"x\" ljust] at (1,1); print B"), "(1,1)");
}

#[test]
fn a_direction_word_on_a_free_arc_follows_dpic() {
    // dpic oracle (all 40 combinations of start direction, sense and word
    // were compared; these are the telling ones). Centre and start never
    // move. A word naming the opposite of the way the arc would leave turns
    // it the other way; the direction left behind is the word, turned.
    let run = |src: &str| {
        draw(&format!(
            "{src}\nprint last arc.c; print last arc.end\nline\n\
             print (last line.end.x - last line.start.x, last line.end.y - last line.start.y)"
        ))
        .diagnostics
        .join(" ")
    };
    assert_eq!(run("arc"), "(0,0.25) (0.25,0.25) (0,0.5)");
    assert_eq!(run("arc right"), "(0,0.25) (0.25,0.25) (0,0.5)");
    assert_eq!(run("arc up"), "(0,0.25) (0.25,0.25) (-0.5,0)");
    assert_eq!(run("arc left"), "(0,0.25) (0.25,0.25) (0,-0.5)");
    assert_eq!(run("arc down"), "(0,0.25) (-0.25,0.25) (-0.5,0)");
    assert_eq!(run("arc cw up"), "(0,-0.25) (-0.25,-0.25) (-0.5,0)");
    assert_eq!(run("arc cw left"), "(0,-0.25) (0.25,-0.25) (0,0.5)");
    assert_eq!(run("up\narc right"), "(-0.25,0) (-0.25,-0.25) (0,-0.5)");
    assert_eq!(run("down\narc cw right"), "(-0.25,0) (-0.25,0.25) (0,0.5)");
    // several words apply one after the other
    assert_eq!(run("arc left up"), "(0,0.25) (-0.25,0.25) (0.5,0)");
    assert_eq!(run("arc cw up down"), "(0,-0.25) (-0.25,-0.25) (0.5,0)");
}

#[test]
fn a_free_arc_is_placed_by_at_and_with_like_dpic() {
    // dpic oracle. rpic used to ignore both on an arc with no `to`.
    let run = |src: &str| {
        draw(&format!(
            "{src}\nprint last arc.c; print last arc.start; print Here"
        ))
        .diagnostics
        .join(" ")
    };
    assert_eq!(run("arc at (1,1)"), "(1,1) (1,0.75) (1.25,1)");
    assert_eq!(run("arc with .c at (1,1)"), "(1,1) (1,0.75) (1.25,1)");
    assert_eq!(run("arc with .n at (1,1)"), "(1,0.75) (1,0.5) (1.25,0.75)");
    assert_eq!(
        run("arc with .start at (1,1)"),
        "(1,1.25) (1,1) (1.25,1.25)"
    );
    assert_eq!(run("arc with .end at (1,1)"), "(0.75,1) (0.75,0.75) (1,1)");
    assert_eq!(
        run("arc with .sw at (1,1)"),
        "(1.176777,1.176777) (1.176777,0.926777) (1.426777,1.176777)"
    );
    assert_eq!(run("arc cw rad 1 at (1,1)"), "(1,1) (1,2) (2,1)");
    assert_eq!(run("up\narc at (1,1)"), "(1,1) (1.25,1) (1,1.25)");
    assert_eq!(run("arc from (2,2) at (1,1)"), "(1,1) (1,0.75) (1.25,1)");
    assert_eq!(
        run("arc \"x\" ljust at (1,1)"),
        "(1.25,1) (1.25,0.75) (1.5,1)"
    );
}

#[test]
fn print_rounds_to_six_decimals_like_dpic() {
    // dpic oracle
    let out = |src: &str| draw(src).diagnostics.join(" ");
    assert_eq!(out("print 1/3"), "0.333333");
    assert_eq!(out("print -2/3"), "-0.666667");
    assert_eq!(out("print 0.1+0.2"), "0.3");
    assert_eq!(out("print 1e-7"), "0");
    assert_eq!(out("print 0.0000005"), "0.000001");
    assert_eq!(out("print 3.9999999"), "4");
    assert_eq!(out("print 1234567.5"), "1234567.5");
    assert_eq!(out("print 123456789"), "123456789");
    assert_eq!(out("print 1e6+0.123456789"), "1000000.123457");
    assert_eq!(out("print (1/3,2/3)"), "(0.333333,0.666667)");
    assert_eq!(out("print (0,-0)"), "(0,0)");
    // only `print` rounds: a number inside a string keeps its digits
    assert_eq!(out("print sprintf(\"%.9f\", 1/3)"), "0.333333333");
}

#[test]
fn placement_reads_its_attributes_in_order_like_dpic() {
    // dpic oracle for every value (found by review of the first version,
    // which read each kind of attribute on its own).
    let out = |src: &str| draw(src).diagnostics.join(" ");
    let b = |j: &str| out(&format!("B: box wid 2 ht 1 \"a\" {j} at (0,0); print B"));
    // a word on an axis already set drops the other axis
    assert_eq!(b("ljust above"), "(1,0.5)");
    assert_eq!(b("ljust above below"), "(0,-0.5)");
    assert_eq!(b("ljust above rjust"), "(-1,0)");
    assert_eq!(b("ljust above ljust"), "(1,0)");
    assert_eq!(b("ljust above below rjust"), "(-1,-0.5)");
    assert_eq!(b("ljust rjust above"), "(-1,0.5)");
    assert_eq!(b("ljust above center"), "(1,0.5)");
    assert_eq!(
        out("B: box \"a\" ljust above \"b\" below at (1,1); print B"),
        "(1,0.75)"
    );
    // the last placement decides; an `at` after a `with` keeps its anchor
    assert_eq!(out("B: box at (1,1) with .c at (2,2); print B"), "(2,2)");
    assert_eq!(out("B: box at (1,1) at (2,2); print B"), "(2,2)");
    assert_eq!(out("B: box with .n at (2,2) at (1,1); print B"), "(1,0.75)");
    // a `with` forgets the justification before it; justification after
    // it takes the anchor's place
    assert_eq!(out("B: box \"x\" ljust with .c at (2,2); print B"), "(2,2)");
    assert_eq!(
        out("B: box \"x\" ljust with .c at (2,2) at (1,1); print B"),
        "(1,1)"
    );
    assert_eq!(
        out("B: box with .c at (1,1) \"x\" ljust; print B"),
        "(1.375,1)"
    );
    assert_eq!(
        out("B: box with .n at (2,2) \"t\" below; print B"),
        "(2,1.75)"
    );
    assert_eq!(
        out("B: [box] with (0,0) at (2,2) \"t\" ljust; print B"),
        "(2.375,2)"
    );
    // text objects
    assert_eq!(
        out("T: \"x\" ljust wid 2 with .c at (1,1); print T"),
        "(1,1)"
    );
    assert_eq!(
        out("T: \"x\" ljust center wid 2 at (1,1); print T"),
        "(2.027778,1)"
    );
    assert_eq!(
        out("T: \"x\" wid 2 with .w at (1,1) ljust; print T"),
        "(2.027778,1)"
    );
    assert_eq!(
        out("T: \"x\" above ljust below at (1,1); print T"),
        "(1,0.921806)"
    );
    // free arcs
    assert_eq!(
        out("A: arc at (1,1) with .start at (2,2); print A.start"),
        "(2,2)"
    );
    assert_eq!(
        out("A: arc with .c at (1,1) \"x\" above; print A"),
        "(1,1.25)"
    );
    assert_eq!(out("A: arc \"x\" above with .c at (1,1); print A"), "(1,1)");
}

#[test]
fn a_length_after_an_arcs_direction_word_is_its_radius_like_dpic() {
    // dpic oracle
    let out = |src: &str| draw(src).diagnostics.join(" ");
    assert_eq!(
        out("arc down 1; print last arc.c; print last arc.end"),
        "(0,1) (-1,1)"
    );
    assert_eq!(out("arc up 1; print last arc.end"), "(1,1)");
    assert_eq!(out("arc down 1 rad 2; print last arc.end"), "(-2,2)");
    assert_eq!(out("arc rad 2 down 1; print last arc.end"), "(-1,1)");
    // the IR says which way the arc is drawn, also when a word reversed it
    for (src, want) in [
        ("arc", false),
        ("arc down", true),
        ("arc cw", true),
        ("arc cw up", false),
    ] {
        match draw(src).shapes.last().unwrap() {
            Shape::Arc { cw, a0, a1, .. } => {
                assert_eq!(*cw, want, "{src}");
                assert_eq!(a1 < a0, want, "{src}");
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn raw_text_after_the_last_shape_is_written_and_may_end_at_a_bracket() {
    // dpic oracle: `command "…"` takes a string, so a `]` may follow it on
    // the line; and text written after the last shape is not lost (the
    // closing `</g>` of Circuit_macros' ex05.m4 was, leaving broken XML).
    let opts = crate::CompileOptions {
        trust: crate::Trust {
            raw_output: true,
            ..Default::default()
        },
        ..Default::default()
    };
    for src in [
        "command \"<g>\"\nline\ncommand \"</g>\"",
        "[ command \"<g>\"; line; command \"</g>\" ]",
        "[ command \"<g>\"; line; command \"</g>\" ]; box",
    ] {
        let d = crate::compile_with_options(src, &opts).unwrap_or_else(|e| panic!("{src}: {e}"));
        let svg = crate::svg::to_svg(&d);
        assert_eq!(svg.matches("<g>").count(), 1, "{src}\n{svg}");
        assert_eq!(
            svg.matches("</g>").count(),
            svg.matches("<g").count(),
            "{src}\n{svg}"
        );
        assert!(
            svg.find("<g>").unwrap() < svg.find("<line").unwrap(),
            "{src}"
        );
    }
}

#[test]
fn a_block_takes_the_size_it_is_given_like_dpic() {
    // dpic oracle: `[ … ] ht h wid w` sizes the block around the centre of
    // what it holds (Circuit_macros' Autologix spaces its gates this way)
    let out = |src: &str| draw(src).diagnostics.join(" ");
    assert_eq!(
        out("B: [box ht 0.3 wid 0.4] ht 1; print (B.ht,B.wid); print B.n; print B.c; print Here"),
        "(1,0.4) (0.2,0.5) (0.2,0) (0.4,0)"
    );
    assert_eq!(
        out("B: [box ht 0.3 wid 0.4] ht 0.1 wid 2; print (B.ht,B.wid); print B.e; print Here"),
        "(0.1,2) (2,0) (2,0)"
    );
    assert_eq!(
        out("B: [A: Here; C: Here] ht 1; print (B.ht,B.wid); print B.n"),
        "(1,0) (0,0.5)"
    );
    assert_eq!(
        out(
            "B: [A: box ht 0.3 wid 0.4] ht 1 with .A.s at (1,1); print B.c; print B.A.c; print B.s"
        ),
        "(1,1.15) (1,1.15) (1,0.65)"
    );
}

#[test]
fn a_line_with_an_arrowhead_takes_room_for_it_like_dpic() {
    // dpic oracle: the back corners of a head at the end of EVERY segment
    // count in the size of the enclosing block, wherever the heads are
    // drawn and even when the line is invisible; a plain line and an arc
    // add nothing.
    let size = |inner: &str| {
        draw(&format!(
            "B: [ORG: Here; {inner}]; print (B.ht,B.wid); print B.sw - B.ORG; print B.ne - B.ORG"
        ))
        .diagnostics
        .join(" ")
    };
    assert_eq!(size("arrow"), "(0.05,0.5) (0,-0.025) (0.5,0.025)");
    assert_eq!(size("line <-"), "(0.05,0.5) (0,-0.025) (0.5,0.025)");
    assert_eq!(size("arrow invis"), "(0.05,0.5) (0,-0.025) (0.5,0.025)");
    assert_eq!(size("arrow up 1"), "(1,0.05) (-0.025,0) (0.025,1)");
    assert_eq!(size("arrow down 1 wid 0.2"), "(1,0.2) (-0.1,-1) (0.1,0)");
    assert_eq!(size("arrow to (1,1)"), "(1,1) (0,0) (1,1)");
    assert_eq!(
        size("arrow to (1,0.001)"),
        "(0.05,1) (0,-0.0241) (1,0.0259)"
    );
    assert_eq!(
        size("arrow right 1 then down 1 then left 1"),
        "(1.05,1.025) (0,-1.025) (1.025,0.025)"
    );
    assert_eq!(
        size("spline -> right 1 then up 1"),
        "(1.025,1.025) (0,-0.025) (1.025,1)"
    );
    assert_eq!(size("line right 1 then up 1"), "(1,1) (0,0) (1,1)");
    assert_eq!(size("arc ->"), "(0.25,0.25) (0,0) (0.25,0.25)");
}

#[test]
fn direction_words_and_to_make_one_end_point_like_dpic() {
    // dpic oracle: inside one segment `right to P` ends at P and `to P
    // right` half an inch right of P; rpic drew two segments
    let pts = |src: &str| match &draw(src).shapes[0] {
        Shape::Path { pts, .. } => pts.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        pts("line from (0,0) right to (1,1)"),
        vec![(0.0, 0.0), (1.0, 1.0)]
    );
    assert_eq!(
        pts("line from (0,0) right 0.3 to (1,1)"),
        vec![(0.0, 0.0), (1.0, 1.0)]
    );
    assert_eq!(
        pts("line from (0,0) to (1,1) right"),
        vec![(0.0, 0.0), (1.5, 1.0)]
    );
    assert_eq!(
        pts("line from (0,0) right 1 to (1,1) up 1"),
        vec![(0.0, 0.0), (1.0, 2.0)]
    );
    assert_eq!(
        pts("line from (0,0) right to (1,1) then up to (1,2)"),
        vec![(0.0, 0.0), (1.0, 1.0), (1.0, 2.0)]
    );
    // unchanged: `then` starts a new segment, `to A to B` keeps both,
    // `by` keeps its vertex
    assert_eq!(
        pts("line from (0,0) right then to (1,1)"),
        vec![(0.0, 0.0), (0.5, 0.0), (1.0, 1.0)]
    );
    assert_eq!(
        pts("line from (0,0) to (1,1) to (2,0)"),
        vec![(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)]
    );
    assert_eq!(
        pts("line from (0,0) by (1,0) to (1,1)"),
        vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]
    );
}

#[test]
fn macro_arguments_need_the_parenthesis_against_the_name_like_dpic() {
    // dpic oracle (m4's rule too): `lf (0.3)` is the macro, then an
    // expression. rpic read it as a call and dropped the expression — the
    // feedback line of examples/figuras/fig04 lost its length that way.
    let out = |src: &str| draw(src).diagnostics.join(" ");
    assert_eq!(
        out("define lf {left}\nline lf (0.3); print last line.end"),
        "(-0.3,0)"
    );
    assert_eq!(
        out("define lf {left}\nline lf(0.3); print last line.end"),
        "(-0.5,0)"
    );
    assert_eq!(out("define f {print \"$1|$2\"}\nf(2,3)"), "2|3");
    assert_eq!(
        out("define g {x = $1 + 1}\ndefine h {g($1)}\nh(4); print x"),
        "5"
    );
    assert_eq!(out("define two {$1 ($2)}\ntwo(print, 7)"), "7");
}

#[test]
fn the_page_fit_does_not_count_glyph_widths_like_dpic() {
    // dpic oracle: a string has no width for `maxpswid`, so a long label
    // does not shrink the picture (rpic scaled 11 Circuit_macros examples
    // down by up to 28 % because of their captions). A picture that is
    // too wide by its shapes is still fitted.
    let rescale = |src: &str| crate::compile(src).unwrap().rescale;
    assert_eq!(
        rescale("box wid 8; \"a very long label that goes on and on\" ljust at last box.e"),
        1.0
    );
    assert_eq!(
        rescale(
            "box wid 8.4 \"a label much wider than its box and wider than the page itself, on and on\""
        ),
        1.0
    );
    assert!(rescale("box wid 9") < 0.95);
    // a text given a width counts with it
    assert!(rescale("box wid 8.4; \"xx\" wid 2 at last box.e") < 0.95);
}

#[test]
fn a_raw_group_takes_over_only_the_paint_it_sets() {
    // dpic's root element carries the default stroke, so inside a raw
    // `<g fill="…">` an outline stays black (the boxes of Circuit_macros'
    // Conn.m4 vanished: rpic left their stroke to a group that set none)
    let opts = crate::CompileOptions {
        trust: crate::Trust {
            raw_output: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let svg = |src: &str| crate::svg::to_svg(&crate::compile_with_options(src, &opts).unwrap());
    let fill_only =
        svg("command \"<g fill=\\\"red\\\">\"\nline right 1 then up 1\ncommand \"</g>\"");
    let line = fill_only
        .lines()
        .find(|l| l.starts_with("<polyline"))
        .unwrap();
    assert!(line.contains("stroke=\"black\""), "{line}");
    assert!(!line.contains("fill="), "{line}");
    let stroke_only = svg(
        "command \"<g stroke=\\\"red\\\" stroke-width=\\\"2\\\">\"\nline right 1 then up 1\ncommand \"</g>\"",
    );
    let line = stroke_only
        .lines()
        .find(|l| l.starts_with("<polyline"))
        .unwrap();
    assert!(!line.contains("stroke=\"black\""), "{line}");
    assert!(line.contains("fill=\"none\""), "{line}");
    // a `stroke-width` alone is not a stroke colour
    let width_only =
        svg("command \"<g stroke-width=\\\"2\\\">\"\nline right 1 then up 1\ncommand \"</g>\"");
    let line = width_only
        .lines()
        .find(|l| l.starts_with("<polyline"))
        .unwrap();
    assert!(line.contains("stroke=\"black\""), "{line}");
}

#[test]
fn review_round_two_cases_follow_dpic() {
    let printed = |src: &str| crate::compile(src).unwrap().diagnostics.join("|");
    // a macro name pasted from `pre$1` still has its `(` against it
    assert_eq!(
        printed("define prelf {print \"$1\"}\ndefine call {pre$1(7)}\ncall(lf)"),
        "7"
    );
    // a block size written before `scaled` grows with the block
    assert_eq!(printed("B: [box] ht 0.5 scaled 2; print B.ht"), "1");
    assert_eq!(printed("B: [box] scaled 2 ht 0.5; print B.ht"), "0.5");
    // `continue` takes arrowhead room for the segments it adds
    assert_eq!(
        printed("B: [arrow right 1; continue up 1]; print (B.wid,B.ht)"),
        "(1.025,1.025)"
    );
    // a justified text object is measured where its box is
    let d = crate::compile("maxpsht=2; box ht 1.3; \"x\" ht 1 above at last box.n").unwrap();
    assert!(d.rescale < 0.9, "{}", d.rescale);
    // `close` ends the pending segment by the same rule as the path's end
    let d = crate::compile("line to (1,0) to (1,1) left 1 close").unwrap();
    let Shape::Path { pts, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(pts.len(), 4, "{pts:?}");
}

#[test]
fn a_raw_group_may_set_its_paint_in_a_style_attribute() {
    let opts = crate::CompileOptions {
        trust: crate::Trust {
            raw_output: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let d = crate::compile_with_options(
        "command \"<g style=\\\"stroke:red;fill:blue\\\">\"\nline right 1 then up 1\ncommand \"</g>\"",
        &opts,
    )
    .unwrap();
    let svg = crate::svg::to_svg(&d);
    let line = svg.lines().find(|l| l.starts_with("<polyline")).unwrap();
    assert!(!line.contains("stroke=\"black\""), "{line}");
    assert!(!line.contains("fill="), "{line}");
}

/// Constructs the Circuit_macros examples use, each read from `dpic -v`
/// (#509): the ones that kept ten examples from compiling.
#[test]
fn circuit_macros_constructs_follow_dpic() {
    let printed = |src: &str| crate::compile(src).unwrap().diagnostics.join("|");
    // `f<A,B>` at a label, alone and in a sum
    assert_eq!(
        printed("A:(0,0);B:(2,1)\nC: 0.5<A,B>\nD: 0.5<A,B> + (1,1)\nprint C.x, D.y"),
        "(1,1.5)"
    );
    assert_eq!(
        printed("A:(0,0); B:(1,2)\nC:0.5<A,B> + B\nprint C"),
        "(1.5,3)"
    );
    // a parenthesised position gives a coordinate inside a pair
    assert_eq!(
        printed("A:(0,0);B:(2,1)\nF: ((1/2 between A and B).x, 1)\nprint F"),
        "(1,1)"
    );
    // a label may be called PE or PS: after a name the dot is a member
    assert_eq!(
        printed(".PS\nJ:[PE: circle thick 3; PS: box]\nprint J.PE.thick, J.PS.wid\n.PE"),
        "(3,0.75)"
    );
    // `.thick`: what the object was drawn with, in points
    assert_eq!(
        printed("Q:[B: box invis]\nprint Q.B.thick\nlinethick=2\nbox\nprint last box.thick"),
        "0.8|2"
    );
    // a line of TeX draws nothing, prints nothing, and is not read as pic
    let d = crate::compile(".PS\n{\\sf\nbox\n}\n\\text{A~B; circle}\nbox; \\it x\n.PE").unwrap();
    assert_eq!(d.shapes.len(), 2);
    assert!(d.diagnostics.is_empty(), "{:?}", d.diagnostics);
    // … with a space before the dot too
    assert_eq!(printed(".PS\nJ:[PE: box]\nprint J .PE.wid\n.PE"), "0.75");
    // labelled blocks nest without the records multiplying
    let deep = format!("{}box{}", "A:[".repeat(40), "]".repeat(40));
    assert_eq!(crate::compile(&deep).unwrap().shapes.len(), 1);
    // ordinals inside a block
    assert_eq!(
        printed(
            "P:[box; [circle; box wid 2] ; box ht 1]\nprint P. 1st [].w\nprint P. 2nd box.ht\n\
             print P. 1st []. 1st box.wid"
        ),
        "(0.75,0)|1|2"
    );
    assert_eq!(
        printed("P:[box; [circle; box wid 2]] scaled 2 at (3,3)\nprint P. 1st []. 1st circle.rad"),
        "0.5"
    );
}

/// `same` takes the previous object's colours, thickness, dashes, `invis`,
/// corner radius and — for a line — arrowheads; `arrow` and `line` are
/// kinds of their own, for `same` and for ordinals (dpic).
#[test]
fn same_copies_how_the_previous_object_was_drawn() {
    let d =
        draw("box invis fill 1 wid 1 ht 0.3 rad 0.1\nbox same with .nw at (0,-1)\nbox same dashed");
    let boxes: Vec<(bool, bool, f64, bool)> = d
        .shapes
        .iter()
        .map(|sh| match sh {
            Shape::Box { style, rad, .. } => (
                style.invis,
                style.fill.is_some(),
                *rad,
                matches!(style.dash, Dash::Dashed(_)),
            ),
            _ => panic!(),
        })
        .collect();
    // a line style written after `same` makes the outline visible again
    assert_eq!(
        boxes,
        [
            (true, true, 0.1, false),
            (true, true, 0.1, false),
            (false, true, 0.1, true)
        ]
    );
    let heads = |src: &str| -> Vec<Arrowheads> {
        draw(src)
            .shapes
            .iter()
            .map(|sh| match sh {
                Shape::Path { arrows, .. } | Shape::Arc { arrows, .. } => *arrows,
                _ => panic!(),
            })
            .collect()
    };
    use Arrowheads::*;
    assert_eq!(heads("line dotted right 0.3 ->\nline same"), [End, End]);
    assert_eq!(
        heads("arrow right 0.3 <->\nline same\narrow same"),
        [Both, None, Both]
    );
    assert_eq!(heads("arc ->\narc same"), [End, None]);
    let printed = |src: &str| crate::compile(src).unwrap().diagnostics.join("|");
    // `line same` after an arrow has no line to copy: the default length
    assert_eq!(
        printed(
            "arrow right 0.3\nline same\nprint last line.len\narrow same\nprint last arrow.len"
        ),
        "0.5|0.3"
    );
    // an arc is drawn again from here: radius, sense and the direction
    // the previous one was entered in; its own words still decide
    assert_eq!(
        printed("arc rad 0.4\narc same cw\nprint last arc.end\nline\nprint last line.end"),
        "(0.8,0)|(0.8,-0.5)"
    );
    assert_eq!(
        printed("arc rad 0.4 from (0,0) to (0.3,0.5)\narc same\nprint last arc.end"),
        "(0.6,1)"
    );
    assert_eq!(
        printed("arc cw rad 0.1\narc same\nprint last arc.rad\nprint last arc.end"),
        "0.1|(0.2,-0.2)"
    );
    // ordinals: `last line` passes over an arrow, and the reverse
    assert_eq!(
        printed(
            "line right 1\narrow right 2\nprint last line.len\nline right 3 ->\nprint last arrow.len, last line.len"
        ),
        "1|(2,3)"
    );
    // `same` stands where it is written: what comes before it is replaced
    assert_eq!(
        printed(
            "box thick 2\nbox thick 3 same\nprint last box.thick\nbox wid 2\nbox wid 3 same\n\
             print last box.wid\nbox same wid 4\nprint last box.wid"
        ),
        "2|2|4"
    );
    // an arc turned by a direction word, and one drawn round a centre
    assert_eq!(
        printed("arc down 1\narc same\nprint last arc.end\nline\nprint last line.end"),
        "(-2,2)|(-2.5,2)"
    );
    assert_eq!(
        printed("arc to (1,0) at (0.5,-1)\narc same\nprint last arc.c"),
        "(1.5,-1)"
    );
    // a named position is not a string for an ordinal
    assert_eq!(
        printed("A:(2,3); T:\"foo\" at (1,1)\nprint 1st \"\""),
        "(1,1)"
    );
    assert_eq!(
        printed("P:[A:(2,3); T:\"foo\"]\nprint P. 1st \"\""),
        "(0,0)"
    );
    // a negative thickness is the default one; a block has none
    assert_eq!(
        printed("box thick -1\nprint last box.thick\nB:[box thick 5]\nprint B.thick"),
        "0.8|0"
    );
    // where dpic finds nothing, the two still count together
    assert_eq!(printed("arrow right 2\nprint last line.len"), "2");
}

// ---- the examples/dpv round (Circuit_macros' *DPV.m4, dpic -v as oracle) ----

#[test]
fn a_comment_may_follow_a_raw_string_or_a_continuation() {
    // `command "…" # note` swallowed the rest of the file (ArrowFnDPV,
    // GrayCodeDPV, BtreeDPV)
    let d = draw("command \"<g>\" # open\nbox\ncommand \"</g>\" # close\nbox");
    assert_eq!(d.shapes.len(), 2);
    // `\# note` still continues the line (CountingDPV)
    assert_eq!(
        printed("line right 1 \\# note\n up 1\nprint last line.end"),
        ["(1,1)"]
    );
}

#[test]
fn the_last_from_and_the_last_to_decide() {
    assert_eq!(
        printed("line from (3,3) from (0,0) to (1,0)\nprint last line.start"),
        ["(0,0)"]
    );
    // sfgDPV: `arc to N -> ccw from A to B with .c at C`
    let out = printed(
        "arc to (2,2) ccw from (0,0) to (1,0) with .c at (0.5,0)\n\
         print last arc.end.x\nprint last arc.start.x",
    );
    assert_eq!(out, ["1", "0"]);
}

#[test]
fn a_bare_length_yields_to_a_direction_in_its_segment() {
    // AdderDPV: `arrow e left d` goes d to the left, and nothing along the
    // direction in force
    let end = |s: &str| printed(&format!("down\n{s} from (0,0)\nprint last line.end"));
    assert_eq!(end("line 0.3"), ["(0,-0.3)"]);
    assert_eq!(end("line 0.3 left 0.5"), ["(-0.5,0)"]);
    assert_eq!(end("line 0.3 left"), ["(-0.5,0)"]);
    assert_eq!(end("line 0.3 up 0.2 left 0.5"), ["(-0.5,0.2)"]);
    assert_eq!(end("line 0.3 then left 0.5"), ["(-0.5,-0.3)"]);
    assert_eq!(end("line 0.3 to (1,1)"), ["(1,1)"]);
}

#[test]
fn invis_and_solid_take_no_operand() {
    // MoreTableDPV: `line invis linewid/10*2` is a short line
    let end = |s: &str| printed(&format!("{s}\nprint last line.end"));
    assert_eq!(end("line invis 0.1"), ["(0.1,0)"]);
    assert_eq!(end("line solid 0.1"), ["(0.1,0)"]);
    assert_eq!(end("line invis linewid/10*2"), ["(0.1,0)"]);
    // the two that take a length keep it
    assert_eq!(end("line dashed 0.1"), ["(0.5,0)"]);
    assert_eq!(end("line dotted 0.1"), ["(0.5,0)"]);
}

#[test]
fn a_body_that_redefines_a_macro_is_read_as_it_runs() {
    // EmarrowsDPV: the macro set by the `if` names the turn of the arc
    // that follows it in the same loop body
    assert_eq!(
        printed(
            "for i=1 to 4 do { if i%2 then {define w {up}} else {define w {down}}\n \
             line w 0.1 right 0.1 }\nprint last line.end"
        ),
        ["(0.4,0)"]
    );
    assert_eq!(
        printed(
            "for i=1 to 3 do { if i==2 then { define w {up 0.2}\n line w } \
             else { line right 0.1 } }\nprint last line.end"
        ),
        ["(0.2,0.2)"]
    );
    // what one turn defines, the next one reads
    assert_eq!(
        printed(
            "define w {right}\nfor i=1 to 2 do {\n A: line w 0.1\n undef w\n \
             define w {up}\n}\nprint A.end"
        ),
        ["(0.1,0.1)"]
    );
    // a body that defines nothing is still parsed once
    assert_eq!(
        printed("define q { box }\nfor i=1 to 2 do { [ q ] }\nprint last [].wid"),
        ["0.75"]
    );
}

#[test]
fn raw_text_with_xlink_gets_the_prefix_declared() {
    let opts = crate::CompileOptions {
        trust: crate::Trust {
            raw_output: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let svg = |src: &str| crate::svg::to_svg(&crate::compile_with_options(src, &opts).unwrap());
    let with = svg("command \"<a xlink:href=\\\"https://rpic.dev\\\">\"\nbox\ncommand \"</a>\"");
    assert!(with.contains("xmlns:xlink=\"http://www.w3.org/1999/xlink\""));
    let without = svg("command \"<g>\"\nbox\ncommand \"</g>\"");
    assert!(!without.contains("xmlns:xlink"));
}

#[test]
fn the_strings_of_a_text_object_share_one_x() {
    // dpic: every string is written at the x the first one's justification
    // gives — the object's centre moved by the last `ljust`/`rjust`, less
    // or plus half the declared width
    let d = draw("\"ab\" ljust \"cdef\" wid 1 at (0,0)");
    let svg = crate::svg::to_svg(&d);
    let xs: Vec<&str> = svg
        .match_indices("<text")
        .map(|(i, _)| {
            let rest = &svg[i..];
            let a = rest.find(" x=\"").unwrap() + 4;
            &rest[a..a + rest[a..].find('"').unwrap()]
        })
        .collect();
    assert_eq!(xs.len(), 2, "{svg}");
    assert_eq!(xs[0], xs[1], "{svg}");
}

#[test]
fn continue_to_a_point_adds_it_once() {
    // WindingsDPV (Circuit_macros 11.2): `continue to A then to B` in a
    // loop put A twice, a corner in the spline
    let d = draw("line from (0,0) to (0,1)\ncontinue to (1,1) then to (1,0)");
    let Shape::Path { pts, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(pts.len(), 4, "{pts:?}");
    let d = draw("line from (0,0) to (0,1)\ncontinue right 1 then down 1 then to (2,2)");
    let Shape::Path { pts, .. } = &d.shapes[0] else {
        panic!()
    };
    assert_eq!(pts.len(), 5, "{pts:?}");
}

#[test]
fn print_to_a_file_needs_the_shell_trust() {
    // InclepsDPV: `print sprintf(…) > "file"`. Not trusted: nothing is
    // written, nothing is printed, a note says so.
    let dir = std::env::temp_dir().join(format!("rpic-print-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("out.txt");
    let src = format!(
        "box\nprint sprintf(\"w=%g\", last box.wid) > \"{0}\"\nprint \"again\" >> \"{0}\"",
        file.display().to_string().replace('\\', "/")
    );
    let d = crate::compile_with_options(&src, &crate::CompileOptions::default()).unwrap();
    assert!(d.diagnostics.is_empty(), "{:?}", d.diagnostics);
    assert!(!file.exists());
    assert!(
        d.notes
            .iter()
            .any(|n| n.message.contains("`print` to a file"))
    );

    let opts = crate::CompileOptions {
        trust: crate::Trust {
            shell: true,
            ..Default::default()
        },
        ..Default::default()
    };
    crate::compile_with_options(&src, &opts).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "w=0.75\nagain\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_justified_text_placed_by_a_corner_stands_clear_of_the_point() {
    // dpic: the justification does not move it; it stands `textoffset`
    // (0.027778 at the default) off the point on each side the corner
    // names, and is set about its own centre line
    let c = |s: &str| printed(&format!("T: \"abc\" {s} (0,0)\nprint T.c"));
    assert_eq!(c("ljust with .w at"), ["(0.027778,0)"]);
    assert_eq!(c("ljust with .e at"), ["(-0.027778,0)"]);
    assert_eq!(c("rjust with .w at"), ["(0.027778,0)"]);
    assert_eq!(c("above with .s at"), ["(0,0.078194)"]);
    assert_eq!(c("ljust above with .ne at"), ["(-0.027778,-0.078194)"]);
    assert_eq!(c("ljust wid 1 ht 0.4 with .w at"), ["(0.527778,0)"]);
    assert_eq!(c("ljust with .c at"), ["(0,0)"]);
    // not justified: placed as written
    assert_eq!(c("wid 1 with .w at"), ["(0.5,0)"]);
    // placed by `at`, the justification moves it, as before
    assert_eq!(c("ljust at"), ["(0.027778,0)"]);
}

#[test]
fn what_follows_a_body_that_redefines_a_macro_reads_the_new_macro() {
    // dpic reads as it runs: the statements after the loop see what the
    // loop defined, at the top level and after a block
    assert_eq!(
        printed(
            "define w {right}\nfor i=1 to 2 do {\n A: line w 0.1\n undef w\n \
             define w {up}\n}\nline w 0.1\nprint last line.end"
        ),
        ["(0.1,0.2)"]
    );
    assert_eq!(
        printed(
            "for i=1 to 2 do { define w {up} }\nline w 0.2\ndefine w {left}\n\
             line w 0.3\nprint last line.end"
        ),
        ["(-0.3,0.2)"]
    );
    assert_eq!(
        printed(
            "x=1\nif x then { define q {box wid 0.3} } else { define q {circle} }\n\
             B: q\nprint B.wid\nundef q\ndefine q {0.25}\nprint q"
        ),
        ["0.3", "0.25"]
    );
    assert_eq!(
        printed(
            "B: [ [ for i=1 to 2 do { define w {up} }\nL: line w 0.2\n] with .c at (1,1)\n \
             line w 0.1 ] with .sw at (2,2)\nprint B.ht\nline w 0.3\nprint last line.end"
        ),
        ["0.2", "(2,2.4)"]
    );
    assert_eq!(
        printed(
            "for i=1 to 2 do { define f { box wid $1 } }\nf(0.3)\nprint last box.wid\n\
             define g { f($1*2) }\ng(0.2)\nprint last box.wid"
        ),
        ["0.3", "0.4"]
    );
}

#[test]
fn many_blocks_do_not_copy_the_variable_table() {
    // CrullerDPV: 4000 variables and 4000 blocks was quadratic (the table
    // copied per block); a regression makes this test take minutes
    let t = std::time::Instant::now();
    let out = printed(
        "for i=1 to 4000 do { v[i] = i }\n\
         s = 0\nfor i=1 to 4000 do { [ t = v[i]; s := s + t; box wid 0.01 ht 0.01 ] }\nprint s",
    );
    assert_eq!(out, ["8002000"]);
    assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
}
