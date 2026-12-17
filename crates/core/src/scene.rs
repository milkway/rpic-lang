//! Scene export: the resolved draw list as versioned, device-independent JSON.
//!
//! This is a *second reader* of the same [`Drawing`] the SVG backend consumes
//! (see `docs/scene-internals.md`): coordinates are final model inches, y-up;
//! curves are serialized as cubic Béziers using the exact constructions the
//! SVG `d` attributes carry; style is descriptors, text stays text. The format
//! is specified in `docs/scene.md` (version 1) and nothing here touches the
//! render backends — computing a scene is opt-in and the default outputs stay
//! byte-identical.

use crate::diagnostic::{Diagnostic, Span};
use crate::geom::Point;
use crate::ir::*;
use crate::svg;

/// Format version emitted in the `scene` field. Bump only on a breaking
/// change (rename/removal/semantic change of a field) — see docs/scene.md §7.
pub const SCENE_VERSION: u32 = 1;

/// Options for the scene export.
#[derive(Debug, Clone, Default)]
pub struct SceneOptions {
    /// Flatten every cubic path into a polyline within this tolerance
    /// (inches). `None` keeps the cubics.
    pub flatten: Option<f64>,
    /// Embed typeset math (`texlabels`) as self-contained SVG glyph fragments
    /// (`outline` keys). Off, math lines carry only their literal + metrics
    /// and raise a `scene_unsupported` warning.
    pub outline: bool,
    /// The source's display name for the scene header (`source` key); the CLI
    /// passes the input file name.
    pub source: Option<String>,
}

/// A built scene: the JSON document plus the `scene_unsupported` warnings the
/// build raised (empty for the vast majority of drawings).
#[derive(Debug, Clone)]
pub struct SceneOutput {
    pub json: String,
    pub warnings: Vec<Diagnostic>,
}

/// Build the scene JSON for a compiled drawing.
pub fn scene_json(d: &Drawing, opts: &SceneOptions) -> SceneOutput {
    let mut sc = Sc {
        d,
        opts,
        out: String::with_capacity(4096),
        warnings: Vec::new(),
        flatten_left: std::cell::Cell::new(FLATTEN_POINT_BUDGET),
        flatten_exhausted: std::cell::Cell::new(false),
    };
    sc.build();
    if !d.raw.is_empty() {
        sc.warnings.push(Diagnostic::new(
            "scene_unsupported",
            "raw `command` text is written to the SVG only; the scene does not carry it",
        ));
    }
    if sc.flatten_exhausted.get() {
        sc.warnings.push(Diagnostic::new(
            "scene_unsupported",
            format!(
                "flatten point budget ({FLATTEN_POINT_BUDGET}) exhausted; \
                 remaining curves were delivered at reduced resolution"
            ),
        ));
    }
    SceneOutput {
        json: sc.out,
        warnings: sc.warnings,
    }
}

struct Sc<'a> {
    d: &'a Drawing,
    opts: &'a SceneOptions,
    out: String,
    warnings: Vec<Diagnostic>,
    /// Remaining `--flatten` point budget for the whole scene (resource cap:
    /// a hostile source with huge splines plus a tiny tolerance cannot
    /// amplify the output unboundedly). `Cell` so the `&self` path builders
    /// can draw it down.
    flatten_left: std::cell::Cell<usize>,
    /// Whether the budget ran out (reported once as `scene_unsupported`).
    flatten_exhausted: std::cell::Cell<bool>,
}

/// Total points `--flatten` may emit per scene. Corpus figures use a few
/// hundred; one million keeps even pathological scenes around tens of MB.
const FLATTEN_POINT_BUDGET: usize = 1_000_000;

// ---- number / string formatting ---------------------------------------------

/// Scene coordinate: 6 decimals, trimmed — the same rounding the SVG uses.
fn snum(x: f64) -> String {
    if !x.is_finite() {
        return "0".to_string();
    }
    let r = (x * 1_000_000.0).round() / 1_000_000.0;
    // the ×1e6 can overflow a finite-but-huge coordinate to infinity, which
    // would print a literal `inf` and break the JSON — fall back to the raw
    // value (already finite; precision is meaningless at that magnitude)
    let r = if r.is_finite() { r } else { x };
    let r = if r == 0.0 { 0.0 } else { r }; // normalise -0
    let mut s = format!("{r:.6}");
    while s.contains('.') && (s.ends_with('0') || s.ends_with('.')) {
        s.pop();
    }
    s
}

/// Full-precision value (the `vars` map): Rust's shortest round-trip decimal.
fn svar(x: f64) -> String {
    if !x.is_finite() {
        return "0".to_string();
    }
    let s = format!("{x}");
    // f64 Display never yields exponents ≥ 1e16 magnitudes as "inf"; it can
    // still print integers without a dot — valid JSON either way.
    s
}

/// A source span as a scene object: `{"line":L,"col":C,"end_col":E[,"file":"…"]}`
/// (positions are relative to their own source unit, as in diagnostics).
fn span_json(s: &Span) -> String {
    let mut out = format!(
        "{{\"line\":{},\"col\":{},\"end_col\":{}",
        s.line, s.col, s.end_col
    );
    if let Some(f) = &s.file {
        out.push_str(&format!(",\"file\":\"{}\"", crate::json_str(f)));
    }
    out.push('}');
    out
}

fn spoint(p: Point) -> String {
    format!("[{},{}]", snum(p.x), snum(p.y))
}

fn spoints(pts: &[Point]) -> String {
    let mut s = String::from("[");
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&spoint(*p));
    }
    s.push(']');
    s
}

// ---- cubic paths -------------------------------------------------------------

/// One subpath: either a cubic chain or a polyline (inherently, or flattened).
struct ScenePath {
    closed: bool,
    start: Point,
    cubics: Vec<[Point; 3]>,
    points: Vec<Point>,
}

impl ScenePath {
    fn from_cubics(start: Point, cubics: Vec<[Point; 3]>, closed: bool) -> Self {
        ScenePath {
            closed,
            start,
            cubics,
            points: Vec::new(),
        }
    }

    fn from_points(points: Vec<Point>, closed: bool) -> Self {
        ScenePath {
            closed,
            start: Point::ZERO,
            cubics: Vec::new(),
            points,
        }
    }

    fn flattened(
        self,
        tol: f64,
        budget: &std::cell::Cell<usize>,
        exhausted: &std::cell::Cell<bool>,
    ) -> Self {
        if self.cubics.is_empty() {
            return self;
        }
        let mut pts = vec![self.start];
        let mut cur = self.start;
        for c in &self.cubics {
            flatten_cubic(cur, c[0], c[1], c[2], tol, 0, &mut pts, budget, exhausted);
            cur = c[2];
        }
        ScenePath::from_points(pts, self.closed)
    }

    fn json(&self) -> String {
        let mut s = String::from("{");
        if self.closed {
            s.push_str("\"closed\":true,");
        }
        if self.points.is_empty() {
            s.push_str(&format!("\"start\":{},\"cubics\":[", spoint(self.start)));
            for (i, c) in self.cubics.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(&format!(
                    "[{},{},{}]",
                    spoint(c[0]),
                    spoint(c[1]),
                    spoint(c[2])
                ));
            }
            s.push(']');
        } else {
            s.push_str(&format!("\"points\":{}", spoints(&self.points)));
        }
        s.push('}');
        s
    }
}

/// Adaptive De Casteljau flattening: subdivide until both control points sit
/// within `tol` of the chord.
#[allow(clippy::too_many_arguments)]
fn flatten_cubic(
    p0: Point,
    c1: Point,
    c2: Point,
    p3: Point,
    tol: f64,
    depth: u32,
    out: &mut Vec<Point>,
    budget: &std::cell::Cell<usize>,
    exhausted: &std::cell::Cell<bool>,
) {
    // Hard per-cubic budget against hostile tolerances (`--flatten 1e-300`):
    // at most 2^12 points — subdivision converges quadratically, so any sane
    // tolerance is reached far earlier on inch-scale geometry. The scene-wide
    // FLATTEN_POINT_BUDGET additionally caps hostile *inputs* (huge splines):
    // once it runs out, curves finish at reduced resolution and the build
    // reports it once, so the output cannot amplify unboundedly.
    const MAX_DEPTH: u32 = 12;
    let left = budget.get();
    if left == 0 {
        exhausted.set(true);
        out.push(p3);
        return;
    }
    if depth >= MAX_DEPTH || cubic_flat(p0, c1, c2, p3, tol) {
        budget.set(left - 1);
        out.push(p3);
        return;
    }
    // split at t = 1/2
    let m01 = (p0 + c1) * 0.5;
    let m12 = (c1 + c2) * 0.5;
    let m23 = (c2 + p3) * 0.5;
    let m012 = (m01 + m12) * 0.5;
    let m123 = (m12 + m23) * 0.5;
    let mid = (m012 + m123) * 0.5;
    flatten_cubic(p0, m01, m012, mid, tol, depth + 1, out, budget, exhausted);
    flatten_cubic(mid, m123, m23, p3, tol, depth + 1, out, budget, exhausted);
}

fn cubic_flat(p0: Point, c1: Point, c2: Point, p3: Point, tol: f64) -> bool {
    let (d1, d2) = (dist_to_segment(c1, p0, p3), dist_to_segment(c2, p0, p3));
    // non-finite geometry can't converge — treat as flat instead of recursing
    if !d1.is_finite() || !d2.is_finite() {
        return true;
    }
    d1 <= tol && d2 <= tol
}

fn dist_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    if len2 <= 1e-24 {
        return p.dist(a);
    }
    let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0);
    p.dist(a + ab * t)
}

/// A line segment as a degenerate cubic (collinear control points).
fn line_cubic(from: Point, to: Point) -> [Point; 3] {
    let d = to - from;
    [from + d * (1.0 / 3.0), from + d * (2.0 / 3.0), to]
}

/// Cubic approximation of a circular arc about `c` from angle `t0` sweeping
/// `da` radians (signed, CCW positive — model space), radius `r`. Slices of
/// ≤ 90° with the standard `k = 4/3·tan(Δ/4)` tangent handles.
fn arc_cubics(c: Point, r: f64, t0: f64, da: f64, out: &mut Vec<[Point; 3]>) {
    if r.abs() < 1e-12 || da.abs() < 1e-12 {
        return;
    }
    let n = ((da.abs() / std::f64::consts::FRAC_PI_2).ceil() as usize).max(1);
    let step = da / n as f64;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    for i in 0..n {
        let a0 = t0 + step * i as f64;
        let a1 = a0 + step;
        let p0 = c + Point::new(a0.cos(), a0.sin()) * r;
        let p1 = c + Point::new(a1.cos(), a1.sin()) * r;
        let c1 = p0 + Point::new(-a0.sin(), a0.cos()) * (k * r);
        let c2 = p1 - Point::new(-a1.sin(), a1.cos()) * (k * r);
        out.push([c1, c2, p1]);
    }
}

/// Cubics for a minor arc (≤ π) given endpoints, radius and direction — the
/// model-space mirror of the SVG backend's `arc_to` pieces (whose `ccw > 0`
/// maps to sweep 0, i.e. counter-clockwise in y-up model space).
fn minor_arc_cubics(from: Point, to: Point, r: f64, ccw: bool, out: &mut Vec<[Point; 3]>) {
    let chord = to - from;
    let half2 = (chord.x * chord.x + chord.y * chord.y) / 4.0;
    if half2 <= 1e-24 {
        return; // coincident endpoints: the SVG draws nothing either
    }
    if r.abs() < 1e-12 {
        out.push(line_cubic(from, to));
        return;
    }
    // SVG F.6.6.2: when the endpoints are farther apart than the diameter,
    // the renderer scales the radius UP so the arc still interpolates both
    // endpoints (a semicircle on the chord). Mirror that exactly — clamping
    // the radius instead put the center right but kept a circle through
    // NEITHER endpoint, visibly distorting small-radius arrowhead wedges.
    let (r, h) = if half2 > r * r {
        (half2.sqrt(), 0.0)
    } else {
        (r.abs(), (r * r - half2).sqrt())
    };
    let mid = (from + to) * 0.5;
    let len = (half2 * 4.0).sqrt();
    let n = Point::new(-chord.y / len, chord.x / len); // rot90 CCW of unit chord
    let c = if ccw { mid + n * h } else { mid - n * h };
    let t0 = (from - c).y.atan2((from - c).x);
    let t1 = (to - c).y.atan2((to - c).x);
    let mut da = t1 - t0;
    // minor arc in the requested direction
    while da <= -std::f64::consts::PI {
        da += 2.0 * std::f64::consts::PI;
    }
    while da > std::f64::consts::PI {
        da -= 2.0 * std::f64::consts::PI;
    }
    if (ccw && da < 0.0) || (!ccw && da > 0.0) {
        da = -da; // h = 0 puts da at ±π exactly; pick the requested direction
    }
    arc_cubics(c, r, t0, da, out);
}

// ---- color normalization -----------------------------------------------------

/// Normalize a resolved style color to `#rrggbb`. `Err` = not reducible.
fn hex_color(s: &str) -> Result<String, ()> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix('#') {
        if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let mut out = String::from("#");
            for ch in hex.chars() {
                let c = ch.to_ascii_lowercase();
                out.push(c);
                out.push(c);
            }
            return Ok(out);
        }
        if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(t.to_ascii_lowercase());
        }
        // #rgba / #rrggbbaa carry alpha, which #rrggbb cannot express —
        // pass through with the scene_unsupported warning like other
        // irreducible values
        return Err(());
    }
    if let Some(body) = t.strip_prefix("rgb(").and_then(|b| b.strip_suffix(')')) {
        let parts: Vec<_> = body.split(',').map(str::trim).collect();
        if parts.len() == 3
            && let (Ok(r), Ok(g), Ok(b)) = (
                parts[0].parse::<u32>(),
                parts[1].parse::<u32>(),
                parts[2].parse::<u32>(),
            )
            && r <= 255
            && g <= 255
            && b <= 255
        {
            return Ok(format!("#{r:02x}{g:02x}{b:02x}"));
        }
        return Err(());
    }
    let lower = t.to_ascii_lowercase();
    CSS_HEX
        .binary_search_by(|(name, _)| name.cmp(&lower.as_str()))
        .map(|i| CSS_HEX[i].1.to_string())
        .map_err(|_| ())
}

/// The CSS Color Module Level 4 extended keywords, sorted, with their sRGB
/// values — the names `color.rs` validates. Used only to *normalize* scene
/// colors; the SVG backend keeps emitting the author's spelling.
static CSS_HEX: &[(&str, &str)] = &[
    ("aliceblue", "#f0f8ff"),
    ("antiquewhite", "#faebd7"),
    ("aqua", "#00ffff"),
    ("aquamarine", "#7fffd4"),
    ("azure", "#f0ffff"),
    ("beige", "#f5f5dc"),
    ("bisque", "#ffe4c4"),
    ("black", "#000000"),
    ("blanchedalmond", "#ffebcd"),
    ("blue", "#0000ff"),
    ("blueviolet", "#8a2be2"),
    ("brown", "#a52a2a"),
    ("burlywood", "#deb887"),
    ("cadetblue", "#5f9ea0"),
    ("chartreuse", "#7fff00"),
    ("chocolate", "#d2691e"),
    ("coral", "#ff7f50"),
    ("cornflowerblue", "#6495ed"),
    ("cornsilk", "#fff8dc"),
    ("crimson", "#dc143c"),
    ("cyan", "#00ffff"),
    ("darkblue", "#00008b"),
    ("darkcyan", "#008b8b"),
    ("darkgoldenrod", "#b8860b"),
    ("darkgray", "#a9a9a9"),
    ("darkgreen", "#006400"),
    ("darkgrey", "#a9a9a9"),
    ("darkkhaki", "#bdb76b"),
    ("darkmagenta", "#8b008b"),
    ("darkolivegreen", "#556b2f"),
    ("darkorange", "#ff8c00"),
    ("darkorchid", "#9932cc"),
    ("darkred", "#8b0000"),
    ("darksalmon", "#e9967a"),
    ("darkseagreen", "#8fbc8f"),
    ("darkslateblue", "#483d8b"),
    ("darkslategray", "#2f4f4f"),
    ("darkslategrey", "#2f4f4f"),
    ("darkturquoise", "#00ced1"),
    ("darkviolet", "#9400d3"),
    ("deeppink", "#ff1493"),
    ("deepskyblue", "#00bfff"),
    ("dimgray", "#696969"),
    ("dimgrey", "#696969"),
    ("dodgerblue", "#1e90ff"),
    ("firebrick", "#b22222"),
    ("floralwhite", "#fffaf0"),
    ("forestgreen", "#228b22"),
    ("fuchsia", "#ff00ff"),
    ("gainsboro", "#dcdcdc"),
    ("ghostwhite", "#f8f8ff"),
    ("gold", "#ffd700"),
    ("goldenrod", "#daa520"),
    ("gray", "#808080"),
    ("green", "#008000"),
    ("greenyellow", "#adff2f"),
    ("grey", "#808080"),
    ("honeydew", "#f0fff0"),
    ("hotpink", "#ff69b4"),
    ("indianred", "#cd5c5c"),
    ("indigo", "#4b0082"),
    ("ivory", "#fffff0"),
    ("khaki", "#f0e68c"),
    ("lavender", "#e6e6fa"),
    ("lavenderblush", "#fff0f5"),
    ("lawngreen", "#7cfc00"),
    ("lemonchiffon", "#fffacd"),
    ("lightblue", "#add8e6"),
    ("lightcoral", "#f08080"),
    ("lightcyan", "#e0ffff"),
    ("lightgoldenrodyellow", "#fafad2"),
    ("lightgray", "#d3d3d3"),
    ("lightgreen", "#90ee90"),
    ("lightgrey", "#d3d3d3"),
    ("lightpink", "#ffb6c1"),
    ("lightsalmon", "#ffa07a"),
    ("lightseagreen", "#20b2aa"),
    ("lightskyblue", "#87cefa"),
    ("lightslategray", "#778899"),
    ("lightslategrey", "#778899"),
    ("lightsteelblue", "#b0c4de"),
    ("lightyellow", "#ffffe0"),
    ("lime", "#00ff00"),
    ("limegreen", "#32cd32"),
    ("linen", "#faf0e6"),
    ("magenta", "#ff00ff"),
    ("maroon", "#800000"),
    ("mediumaquamarine", "#66cdaa"),
    ("mediumblue", "#0000cd"),
    ("mediumorchid", "#ba55d3"),
    ("mediumpurple", "#9370db"),
    ("mediumseagreen", "#3cb371"),
    ("mediumslateblue", "#7b68ee"),
    ("mediumspringgreen", "#00fa9a"),
    ("mediumturquoise", "#48d1cc"),
    ("mediumvioletred", "#c71585"),
    ("midnightblue", "#191970"),
    ("mintcream", "#f5fffa"),
    ("mistyrose", "#ffe4e1"),
    ("moccasin", "#ffe4b5"),
    ("navajowhite", "#ffdead"),
    ("navy", "#000080"),
    ("oldlace", "#fdf5e6"),
    ("olive", "#808000"),
    ("olivedrab", "#6b8e23"),
    ("orange", "#ffa500"),
    ("orangered", "#ff4500"),
    ("orchid", "#da70d6"),
    ("palegoldenrod", "#eee8aa"),
    ("palegreen", "#98fb98"),
    ("paleturquoise", "#afeeee"),
    ("palevioletred", "#db7093"),
    ("papayawhip", "#ffefd5"),
    ("peachpuff", "#ffdab9"),
    ("peru", "#cd853f"),
    ("pink", "#ffc0cb"),
    ("plum", "#dda0dd"),
    ("powderblue", "#b0e0e6"),
    ("purple", "#800080"),
    ("rebeccapurple", "#663399"),
    ("red", "#ff0000"),
    ("rosybrown", "#bc8f8f"),
    ("royalblue", "#4169e1"),
    ("saddlebrown", "#8b4513"),
    ("salmon", "#fa8072"),
    ("sandybrown", "#f4a460"),
    ("seagreen", "#2e8b57"),
    ("seashell", "#fff5ee"),
    ("sienna", "#a0522d"),
    ("silver", "#c0c0c0"),
    ("skyblue", "#87ceeb"),
    ("slateblue", "#6a5acd"),
    ("slategray", "#708090"),
    ("slategrey", "#708090"),
    ("snow", "#fffafa"),
    ("springgreen", "#00ff7f"),
    ("steelblue", "#4682b4"),
    ("tan", "#d2b48c"),
    ("teal", "#008080"),
    ("thistle", "#d8bfd8"),
    ("tomato", "#ff6347"),
    ("turquoise", "#40e0d0"),
    ("violet", "#ee82ee"),
    ("wheat", "#f5deb3"),
    ("white", "#ffffff"),
    ("whitesmoke", "#f5f5f5"),
    ("yellow", "#ffff00"),
    ("yellowgreen", "#9acd32"),
];

// ---- the builder -------------------------------------------------------------

impl<'a> Sc<'a> {
    fn build(&mut self) {
        let d = self.d;
        // the one canvas-geometry source, shared with the SVG emitter — the
        // documented mapping svg_px = ((x+ox)·96, (h−(y+oy))·96) holds by
        // construction, not by parallel arithmetic
        let frame = svg::canvas_frame(d);
        let m = d.canvas_margin;
        let (w, h) = (frame.w, frame.h);
        let (ox, oy) = frame.origin(m);

        self.out.push_str(&format!(
            "{{\"scene\":{SCENE_VERSION},\"units\":\"in\",\"y_up\":true,\"canvas\":{{\"w\":{},\"h\":{},\"margin\":{{\"top\":{},\"right\":{},\"bottom\":{},\"left\":{}}},\"origin\":[{},{}]}}",
            snum(w),
            snum(h),
            snum(m.top),
            snum(m.right),
            snum(m.bottom),
            snum(m.left),
            snum(ox),
            snum(oy),
        ));
        // the whole-picture rescale factor (`.PS <w>`, `maxps*`); `vars` are
        // pre-rescale, so consumers relating a variable to geometry need it
        self.out
            .push_str(&format!(",\"rescale\":{}", snum(d.rescale)));
        if let Some(src) = &self.opts.source {
            self.out
                .push_str(&format!(",\"source\":\"{}\"", crate::json_str(src)));
        }
        // vars: sorted by name for deterministic output
        let mut vars: Vec<&(String, f64)> = d.vars.iter().collect();
        vars.sort_by(|a, b| a.0.cmp(&b.0));
        self.out.push_str(",\"vars\":{");
        for (i, (k, v)) in vars.iter().enumerate() {
            if i > 0 {
                self.out.push(',');
            }
            self.out
                .push_str(&format!("\"{}\":{}", crate::json_str(k), svar(*v)));
        }
        // named places: `Label: position` statements, evaluation order
        self.out.push_str("},\"places\":[");
        for (i, p) in d.places.iter().enumerate() {
            if i > 0 {
                self.out.push(',');
            }
            self.out.push_str(&format!(
                "{{\"label\":\"{}\",\"at\":{}",
                crate::json_str(&p.label),
                spoint(p.at)
            ));
            if p.block.is_some() {
                self.out
                    .push_str(&format!(",\"block\":{}", block_path_json(d, p.block)));
            }
            if let Some(sp) = &p.span {
                self.out.push_str(&format!(",\"span\":{}", span_json(sp)));
            }
            self.out.push('}');
        }
        self.out.push_str("],\"items\":[");
        self.items();
        self.out.push_str("]}");
    }

    fn items(&mut self) {
        let d = self.d;
        // draw order: the SVG emitter's stable (layer, index) sort
        let mut order: Vec<usize> = (0..d.shapes.len()).collect();
        order.sort_by_key(|&i| (d.shape_layers.get(i).copied().unwrap_or(0), i));
        // draw position of each shape
        let mut pos_of = vec![0usize; d.shapes.len()];
        for (pos, &i) in order.iter().enumerate() {
            pos_of[i] = pos;
        }
        // block items are interleaved right before their earliest-drawn child,
        // outermost first when several share it
        let mut at_pos: Vec<Vec<usize>> = vec![Vec::new(); order.len() + 1];
        let mut entries: Vec<(usize, usize, usize)> = (0..d.blocks.len())
            .map(|b| {
                let (lo, hi) = d.blocks[b].shapes;
                let first = (lo..hi).map(|s| pos_of[s]).min().unwrap_or(0);
                (first, block_depth(d, b), b)
            })
            .collect();
        entries.sort();
        for (first, _, b) in entries {
            at_pos[first].push(b);
        }

        // Direct children per block, each built in ONE pass (a per-block scan
        // over all blocks would be quadratic in heavily-blocked sources).
        let mut child_shapes: Vec<Vec<usize>> = vec![Vec::new(); d.blocks.len()];
        for (s, b) in d.shape_blocks.iter().enumerate() {
            if let Some(b) = *b
                && b < child_shapes.len()
            {
                child_shapes[b].push(s);
            }
        }
        let mut child_blocks: Vec<Vec<usize>> = vec![Vec::new(); d.blocks.len()];
        for (j, inner) in d.blocks.iter().enumerate() {
            if let Some(p) = inner.parent
                && p < child_blocks.len()
            {
                child_blocks[p].push(j);
            }
        }

        let mut wrote = false;
        for (pos, &i) in order.iter().enumerate() {
            for &b in &at_pos[pos] {
                if wrote {
                    self.out.push(',');
                }
                wrote = true;
                self.block_item(b, &child_shapes[b], &child_blocks[b]);
            }
            if wrote {
                self.out.push(',');
            }
            wrote = true;
            self.shape_item(i, pos);
        }
    }

    fn block_item(&mut self, b: usize, child_shapes: &[usize], child_blocks: &[usize]) {
        let d = self.d;
        let info = &d.blocks[b];
        self.out
            .push_str(&format!("{{\"id\":\"blk{b}\",\"kind\":\"block\""));
        if let Some(l) = &info.label {
            self.out
                .push_str(&format!(",\"label\":\"{}\"", crate::json_str(l)));
        }
        if let Some(p) = info.parent {
            self.out
                .push_str(&format!(",\"block\":{}", block_path_json(d, Some(p))));
        }
        // provenance: the outermost macro call that produced the block (or
        // the inline `[`), and the call itself
        if let Some(sp) = &info.span {
            self.out.push_str(&format!(",\"span\":{}", span_json(sp)));
        }
        if let Some(c) = &info.call {
            self.out.push_str(&format!(
                ",\"call\":{{\"name\":\"{}\",\"args\":[",
                crate::json_str(&c.name)
            ));
            for (i, a) in c.args.iter().enumerate() {
                if i > 0 {
                    self.out.push(',');
                }
                self.out.push_str(&format!("\"{}\"", crate::json_str(a)));
            }
            self.out
                .push_str(&format!("],\"raw_args\":{}}}", crate::raw_args_json(c)));
        }
        self.out.push_str(",\"items\":[");
        let mut first = true;
        for s in child_shapes {
            if !first {
                self.out.push(',');
            }
            first = false;
            self.out.push_str(&format!("\"s{s}\""));
        }
        for j in child_blocks {
            if !first {
                self.out.push(',');
            }
            first = false;
            self.out.push_str(&format!("\"blk{j}\""));
        }
        self.out.push_str("]}");
    }

    fn shape_item(&mut self, i: usize, z: usize) {
        let d = self.d;
        let sh = &d.shapes[i];
        let kind = scene_kind(sh);
        self.out
            .push_str(&format!("{{\"id\":\"s{i}\",\"kind\":\"{kind}\",\"z\":{z}"));
        if let Some(l) = d.shape_labels.get(i).and_then(|l| l.as_deref()) {
            self.out
                .push_str(&format!(",\"label\":\"{}\"", crate::json_str(l)));
        }
        if let Some(b) = d.shape_blocks.get(i).copied().flatten() {
            self.out
                .push_str(&format!(",\"block\":{}", block_path_json(d, Some(b))));
        }
        if let Some(c) = d.shape_classes.get(i).and_then(|c| c.as_deref()) {
            self.out
                .push_str(&format!(",\"class\":\"{}\"", crate::json_str(c)));
        }
        if let Some(l) = d.shape_links.get(i).and_then(|l| l.as_deref()) {
            self.out
                .push_str(&format!(",\"link\":\"{}\"", crate::json_str(l)));
        }
        let span = d.shape_spans.get(i).and_then(|s| s.clone());
        // source provenance, as block items have (0.14, additive)
        if let Some(sp) = &span {
            self.out.push_str(&format!(",\"span\":{}", span_json(sp)));
        }
        self.shape_body(sh, span);
        self.out.push('}');
    }

    fn shape_body(&mut self, sh: &Shape, span: Option<Span>) {
        match sh {
            Shape::Box {
                c,
                w,
                h,
                rad,
                style,
                text,
            } => {
                self.out.push_str(&format!(
                    ",\"at\":{},\"w\":{},\"h\":{}",
                    spoint(*c),
                    snum(w.abs()),
                    snum(h.abs())
                ));
                if *rad > 0.0 {
                    self.out.push_str(&format!(",\"rad\":{}", snum(*rad)));
                }
                self.closed_style(style, text, *c, span);
            }
            Shape::Circle {
                c, r, style, text, ..
            } => {
                self.out
                    .push_str(&format!(",\"at\":{},\"r\":{}", spoint(*c), snum(r.abs())));
                self.closed_style(style, text, *c, span);
            }
            Shape::Ellipse {
                c,
                w,
                h,
                style,
                text,
            } => {
                self.out.push_str(&format!(
                    ",\"at\":{},\"w\":{},\"h\":{}",
                    spoint(*c),
                    snum(w.abs()),
                    snum(h.abs())
                ));
                self.closed_style(style, text, *c, span);
            }
            Shape::Path {
                pts,
                closed,
                arrows,
                style,
                text,
            } => {
                let stroked = !style.invis && pts.len() >= 2;
                // the SVG fills an open path only in its >2-point branch — a
                // 2-point `line … fill` paints no area there, so neither does
                // the scene (fidelity over symmetry)
                let filled = svg::open_fill_is_visible(style) && pts.len() > 2;
                let trimmed = stroked && *arrows != Arrowheads::None;
                let draw_pts: Vec<Point> = if trimmed {
                    svg::path_stroke_points_model(pts, *arrows, style)
                } else {
                    pts.clone()
                };
                self.out
                    .push_str(&format!(",\"points\":{}", spoints(&draw_pts)));
                if *closed {
                    self.out.push_str(",\"closed\":true");
                }
                if filled && trimmed {
                    self.out
                        .push_str(&format!(",\"fillPoints\":{}", spoints(pts)));
                }
                if trimmed {
                    self.heads_straight(pts, *arrows, style);
                }
                if stroked {
                    self.stroke_json(style, span.clone());
                }
                if filled {
                    self.fill_json(style, span.clone());
                    self.opacity_json(style);
                }
                let has_text = self.text_json(
                    svg::path_text_point(pts, *closed).unwrap_or(Point::ZERO),
                    text,
                    None,
                    span,
                );
                if !stroked && !filled && !has_text {
                    self.out.push_str(",\"hidden\":true");
                }
            }
            Shape::Spline {
                pts,
                tension,
                arrows,
                style,
                text,
            } => {
                let stroked = !style.invis && pts.len() >= 2;
                let filled = svg::open_fill_is_visible(style);
                let trimmed = stroked && *arrows != Arrowheads::None;
                let draw_pts: Vec<Point> = if trimmed {
                    svg::path_stroke_points_model(pts, *arrows, style)
                } else {
                    pts.clone()
                };
                self.out.push_str(",\"paths\":[");
                self.out
                    .push_str(&self.spline_scene_path(&draw_pts, *tension).json());
                self.out.push(']');
                if filled && trimmed {
                    self.out.push_str(&format!(
                        ",\"fillPaths\":[{}]",
                        self.spline_scene_path(pts, *tension).json()
                    ));
                }
                if trimmed {
                    self.heads_straight(pts, *arrows, style);
                }
                if stroked {
                    self.stroke_json(style, span.clone());
                }
                if filled {
                    self.fill_json(style, span.clone());
                    self.opacity_json(style);
                }
                let has_text =
                    self.text_json(svg::midpoint(pts).unwrap_or(Point::ZERO), text, None, span);
                if !stroked && !filled && !has_text {
                    self.out.push_str(",\"hidden\":true");
                }
            }
            Shape::Arc {
                c,
                r,
                a0,
                a1,
                cw: _,
                arrows,
                style,
                text,
            } => {
                let stroked = !style.invis;
                let filled = svg::open_fill_is_visible(style);
                let start0 = *c + Point::new(a0.cos(), a0.sin()) * *r;
                let end0 = *c + Point::new(a1.cos(), a1.sin()) * *r;
                let angle0 = *a1 - *a0;
                let mut heads: Vec<String> = Vec::new();
                let (start, end) = if stroked && *r > 1e-9 {
                    let mut s = start0;
                    let mut e = end0;
                    if matches!(arrows, Arrowheads::Start | Arrowheads::Both) {
                        let (p, json) = self.arc_head(*c, s, *r, angle0, style, "start");
                        s = p;
                        heads.push(json);
                    }
                    if matches!(arrows, Arrowheads::End | Arrowheads::Both) {
                        let (p, json) = self.arc_head(*c, e, -*r, angle0, style, "end");
                        e = p;
                        heads.push(json);
                    }
                    (s, e)
                } else {
                    (start0, end0)
                };
                // the stroked arc (head-adjusted); fillPaths when it differs
                let path = if stroked {
                    let angle = svg::arc_angle_between(*c, start, end, angle0);
                    self.arc_scene_path(*c, *r, start, angle)
                } else {
                    self.arc_scene_path(*c, *r, start0, angle0)
                };
                self.out.push_str(&format!(",\"paths\":[{}]", path.json()));
                if filled && stroked && !heads.is_empty() {
                    self.out.push_str(&format!(
                        ",\"fillPaths\":[{}]",
                        self.arc_scene_path(*c, *r, start0, angle0).json()
                    ));
                }
                if !heads.is_empty() {
                    self.out
                        .push_str(&format!(",\"heads\":[{}]", heads.join(",")));
                }
                if stroked {
                    self.stroke_json(style, span.clone());
                }
                if filled {
                    self.fill_json(style, span.clone());
                    self.opacity_json(style);
                }
                let has_text = self.text_json(*c, text, None, span);
                if !stroked && !filled && !has_text {
                    self.out.push_str(",\"hidden\":true");
                }
            }
            Shape::Brace {
                cubics,
                label_at,
                style,
                text,
                ..
            } => {
                let stroked = !style.invis && !cubics.is_empty();
                if !cubics.is_empty() {
                    let start = cubics[0][0];
                    let segs: Vec<[Point; 3]> = cubics.iter().map(|c| [c[1], c[2], c[3]]).collect();
                    let mut p = ScenePath::from_cubics(start, segs, false);
                    if let Some(tol) = self.opts.flatten {
                        p = p.flattened(tol, &self.flatten_left, &self.flatten_exhausted);
                    }
                    self.out.push_str(&format!(",\"paths\":[{}]", p.json()));
                }
                if stroked {
                    self.stroke_json(style, span.clone());
                }
                let has_text = self.text_json(*label_at, text, None, span);
                if !stroked && !has_text {
                    self.out.push_str(",\"hidden\":true");
                }
            }
            Shape::Text {
                at,
                text,
                w,
                h,
                standalone,
                ..
            } => {
                self.out.push_str(&format!(",\"at\":{}", spoint(*at)));
                let dims = if *standalone { Some((*w, *h)) } else { None };
                let has_text = self.text_json(*at, text, dims, span);
                if !has_text {
                    self.out.push_str(",\"hidden\":true");
                }
            }
        }
    }

    /// Shared tail for the closed shapes (box/circle/ellipse): stroke/fill/
    /// opacity/text/hidden, mirroring the SVG's `closed_shape_is_visible` +
    /// `paint` rules.
    fn closed_style(&mut self, style: &Style, text: &[TextLine], at: Point, span: Option<Span>) {
        let visible = svg::closed_shape_is_visible(style);
        let stroked = visible && !style.invis;
        let filled = style.fill.is_some() || style.hatch.is_some() || style.gradient.is_some();
        if stroked {
            self.stroke_json(style, span.clone());
        }
        if filled {
            self.fill_json(style, span.clone());
            self.opacity_json(style);
        }
        let has_text = self.text_json(at, text, None, span);
        if !stroked && !filled && !has_text {
            self.out.push_str(",\"hidden\":true");
        }
    }

    fn spline_scene_path(&self, pts: &[Point], tension: Option<f64>) -> ScenePath {
        let mut p = if pts.len() < 3 {
            ScenePath::from_points(pts.to_vec(), false)
        } else {
            let (start, cubics) = svg::spline_cubics(pts, tension);
            ScenePath::from_cubics(start, cubics, false)
        };
        if let Some(tol) = self.opts.flatten {
            p = p.flattened(tol, &self.flatten_left, &self.flatten_exhausted);
        }
        p
    }

    fn arc_scene_path(&self, c: Point, r: f64, start: Point, angle: f64) -> ScenePath {
        let t0 = (start - c).y.atan2((start - c).x);
        let mut cubics = Vec::new();
        arc_cubics(c, r.abs(), t0, angle, &mut cubics);
        if cubics.is_empty() {
            // degenerate arc (zero radius or sweep): the SVG's `A` command
            // paints nothing; a one-point polyline says the same and keeps
            // the path schema-valid (an empty `cubics` list would not be)
            return ScenePath::from_points(vec![start], false);
        }
        let mut p = ScenePath::from_cubics(start, cubics, false);
        if let Some(tol) = self.opts.flatten {
            p = p.flattened(tol, &self.flatten_left, &self.flatten_exhausted);
        }
        p
    }

    /// Straight-path arrowheads (line/arrow/spline): the SVG's filled triangle
    /// or open polyline, from the *untrimmed* tip (like `Svg::arrowheads`).
    fn heads_straight(&mut self, pts: &[Point], arrows: Arrowheads, style: &Style) {
        if pts.len() < 2 {
            return;
        }
        let mut heads: Vec<String> = Vec::new();
        let mut head = |at: &str, tip: Point, from: Point| {
            if style.arrow_filled {
                if let Some((l, p, r, se)) = svg::filled_arrowhead_points_model(tip, from, style) {
                    let pts = if style.arrow_notched {
                        spoints(&[svg::arrowhead_notch(l, p, r, se), l, p, r])
                    } else {
                        spoints(&[l, p, r])
                    };
                    heads.push(format!(
                        "{{\"at\":\"{at}\",\"filled\":true,\"points\":{pts}}}"
                    ));
                }
            } else if let Some((l, p, r)) = svg::open_arrowhead_points_model(tip, from, style) {
                heads.push(format!(
                    "{{\"at\":\"{at}\",\"filled\":false,\"points\":{}}}",
                    spoints(&[l, p, r])
                ));
            }
        };
        if matches!(arrows, Arrowheads::End | Arrowheads::Both) {
            head("end", pts[pts.len() - 1], pts[pts.len() - 2]);
        }
        if matches!(arrows, Arrowheads::Start | Arrowheads::Both) {
            head("start", pts[0], pts[1]);
        }
        if !heads.is_empty() {
            self.out
                .push_str(&format!(",\"heads\":[{}]", heads.join(",")));
        }
    }

    /// Arc arrowhead: the curved wedge the SVG paints, as a closed cubic
    /// path, plus the adjusted arc endpoint — the model-space mirror of
    /// `Svg::arc_arrowhead_path`.
    fn arc_head(
        &self,
        c: Point,
        point: Point,
        signed_r: f64,
        angle: f64,
        style: &Style,
        at: &str,
    ) -> (Point, String) {
        let atyp = if style.arrow_filled { 2 } else { 0 };
        let geom = svg::arc_head_geometry(
            c,
            point,
            atyp,
            style.arrow_ht,
            style.arrow_wid,
            style.thick.filter(|t| *t >= 0.0).unwrap_or(0.8),
            signed_r,
            angle,
        );
        let r = signed_r.abs();
        let ccw = geom.ccw > 0.0;
        let mut cubics: Vec<[Point; 3]> = Vec::new();
        let mut cur: Point;
        let start: Point;
        let line_to = |cubics: &mut Vec<[Point; 3]>, from: Point, to: Point| {
            if from.dist(to) > 1e-12 {
                cubics.push(line_cubic(from, to));
            }
        };
        if atyp == 0 && geom.lwi < ((geom.wid - geom.lwi) / 2.0) {
            start = geom.px;
            cur = start;
            let q = svg::prop(geom.ai, geom.ci, r + geom.lwi, -geom.lwi, r);
            minor_arc_cubics(cur, q, r + geom.lwi, ccw, &mut cubics);
            cur = q;
            line_to(&mut cubics, cur, geom.ai);
            cur = geom.ai;
            minor_arc_cubics(cur, point, r, !ccw, &mut cubics);
            cur = point;
            minor_arc_cubics(cur, geom.ao, r, ccw, &mut cubics);
            cur = geom.ao;
            let q2 = svg::prop(geom.ao, geom.co, r - geom.lwi, geom.lwi, r);
            line_to(&mut cubics, cur, q2);
            cur = q2;
            minor_arc_cubics(cur, geom.px, r - geom.lwi, !ccw, &mut cubics);
        } else if style.arrow_notched {
            start = geom.px;
            cur = start;
            minor_arc_cubics(cur, geom.ai, r, ccw, &mut cubics);
            cur = geom.ai;
            minor_arc_cubics(cur, point, r, !ccw, &mut cubics);
            cur = point;
            minor_arc_cubics(cur, geom.ao, r, ccw, &mut cubics);
            cur = geom.ao;
            minor_arc_cubics(cur, start, r, !ccw, &mut cubics);
        } else {
            start = (geom.ao + geom.ai) * 0.5;
            cur = start;
            line_to(&mut cubics, cur, geom.ai);
            cur = geom.ai;
            minor_arc_cubics(cur, point, r, !ccw, &mut cubics);
            cur = point;
            minor_arc_cubics(cur, geom.ao, r, ccw, &mut cubics);
            cur = geom.ao;
            line_to(&mut cubics, cur, start);
        }
        let mut p = if cubics.is_empty() {
            // fully degenerate head geometry: keep the path schema-valid
            ScenePath::from_points(vec![start], true)
        } else {
            ScenePath::from_cubics(start, cubics, true)
        };
        if let Some(tol) = self.opts.flatten {
            p = p.flattened(tol, &self.flatten_left, &self.flatten_exhausted);
        }
        let json = format!(
            "{{\"at\":\"{at}\",\"filled\":{},\"path\":{}}}",
            style.arrow_filled,
            p.json()
        );
        (geom.point, json)
    }

    // ---- style ----------------------------------------------------------

    fn color(&mut self, s: &str, span: &Option<Span>) -> String {
        match hex_color(s) {
            Ok(h) => h,
            Err(()) => {
                let mut d = Diagnostic::new(
                    "scene_unsupported",
                    format!("color `{s}` cannot be normalized to hex; passed through verbatim"),
                );
                if let Some(sp) = span {
                    d = d.at(sp.clone());
                }
                self.warnings.push(d);
                s.to_string()
            }
        }
    }

    fn stroke_json(&mut self, style: &Style, span: Option<Span>) {
        let color = self.color(style.stroke.as_deref().unwrap_or("black"), &span);
        self.out.push_str(&format!(
            ",\"stroke\":{{\"color\":\"{}\",\"width\":{}",
            crate::json_str(&color),
            snum(style.thick.filter(|t| *t >= 0.0).unwrap_or(0.8))
        ));
        match style.dash {
            Dash::Solid => {}
            Dash::Dashed(w) => self.out.push_str(&format!(
                ",\"dash\":{{\"kind\":\"dashed\",\"len\":{}}}",
                snum(w)
            )),
            Dash::Dotted(gap) => match gap {
                Some(g) => self.out.push_str(&format!(
                    ",\"dash\":{{\"kind\":\"dotted\",\"gap\":{}}}",
                    snum(g)
                )),
                None => self.out.push_str(",\"dash\":{\"kind\":\"dotted\"}"),
            },
        }
        self.out.push('}');
    }

    fn fill_json(&mut self, style: &Style, span: Option<Span>) {
        self.out.push_str(",\"fill\":{");
        let mut first = true;
        if let Some(f) = &style.fill {
            let hex = match f {
                Fill::Gray(g) => {
                    let v = svg::gray_channel(*g);
                    format!("#{v:02x}{v:02x}{v:02x}")
                }
                Fill::Color(c) => self.color(c, &span),
            };
            self.out
                .push_str(&format!("\"color\":\"{}\"", crate::json_str(&hex)));
            first = false;
        }
        if let Some(g) = &style.gradient {
            if !first {
                self.out.push(',');
            }
            first = false;
            let from = self.color(&g.from, &span);
            let to = self.color(&g.to, &span);
            self.out.push_str(&format!(
                "\"gradient\":{{\"angle\":{},\"stops\":[{{\"offset\":0,\"color\":\"{}\"}},{{\"offset\":1,\"color\":\"{}\"}}]}}",
                snum(g.angle),
                crate::json_str(&from),
                crate::json_str(&to)
            ));
        }
        if let Some(hch) = &style.hatch {
            if !first {
                self.out.push(',');
            }
            let color = self.color(&hch.color, &span);
            self.out.push_str(&format!(
                "\"hatch\":{{\"angle\":{},\"spacing\":{},\"width\":{},\"color\":\"{}\",\"cross\":{}}}",
                snum(hch.angle),
                snum(hch.sep),
                snum(hch.width),
                crate::json_str(&color),
                hch.cross
            ));
        }
        self.out.push('}');
    }

    fn opacity_json(&mut self, style: &Style) {
        if let Some(o) = style.fill_opacity {
            self.out.push_str(&format!(",\"opacity\":{}", snum(o)));
        }
    }

    // ---- text -------------------------------------------------------------

    /// Emit the `text` array for a shape's attached (or standalone) lines,
    /// replicating `Svg::write_text`'s model-space layout: per-line baseline
    /// anchor point + pic compass anchor. Returns whether anything visible
    /// was emitted.
    fn text_json(
        &mut self,
        center: Point,
        lines: &[TextLine],
        standalone_dims: Option<(f64, f64)>,
        span: Option<Span>,
    ) -> bool {
        if lines.is_empty() {
            return false;
        }
        let standalone = standalone_dims.is_some();
        let v = stack_divisor(lines);
        let lineskip = standalone_dims
            .map(|(_, h)| h)
            .filter(|_| v.abs() > 1e-12)
            .map(|h| h / v)
            .unwrap_or(FONT_PT_CLASSIC / 72.0);
        let xheight = lineskip * DP_TEXT_RATIO;
        let font_pt = lineskip * 72.0;
        let mut y = center.y + (v * lineskip / 2.0) - xheight;
        let mut visible = false;
        let mut parts: Vec<String> = Vec::new();
        for (row, line) in lines.iter().enumerate() {
            let just_offset = xheight / 2.0 + line.text_offset;
            let standalone_half_width = standalone_dims
                .map(|(w, _)| {
                    if w.abs() > 1e-12 {
                        w / 2.0
                    } else {
                        line.text_offset
                    }
                })
                .unwrap_or(0.0);
            let x = center.x
                + match line.halign {
                    -1 if standalone => standalone_half_width,
                    1 if standalone => -standalone_half_width,
                    -1 => line.text_offset,
                    1 => -line.text_offset,
                    _ => 0.0,
                };
            let baseline_y = y + (line.valign as f64) * just_offset;
            y -= lineskip;
            if line.s.is_empty() && line.math.is_none() {
                continue;
            }
            visible = visible || !line.s.is_empty() || line.math.is_some();
            let anchor = compass(line.halign, line.valign);
            let mut t = format!(
                "{{\"text\":\"{}\",\"at\":[{},{}],\"anchor\":\"{anchor}\"",
                crate::json_str(&crate::textmarkup::plain(&line.s)),
                snum(x),
                snum(baseline_y)
            );
            // The string as written, when it is not what the reader sees
            // (#493, DECISIONS S17): a consumer that knows tspans can use it.
            if crate::textmarkup::may_have_markup(&line.s)
                && crate::textmarkup::plain(&line.s) != line.s
            {
                t.push_str(&format!(",\"markup\":\"{}\"", crate::json_str(&line.s)));
            }
            t.push_str(&format!(
                ",\"font\":{{\"size\":{}",
                snum(line.size_pt.unwrap_or(font_pt))
            ));
            if let Some(f) = &line.family {
                t.push_str(&format!(",\"family\":\"{}\"", crate::json_str(f)));
            }
            if line.bold {
                t.push_str(",\"bold\":true");
            }
            if line.italic {
                t.push_str(",\"italic\":true");
            }
            t.push('}');
            if let Some(deg) = line.rotate {
                t.push_str(&format!(",\"rotation\":{}", snum(deg)));
            }
            if let Some(m) = &line.math {
                t.push_str(&format!(
                    ",\"math\":{{\"width\":{},\"height\":{},\"depth\":{}}}",
                    snum(m.width),
                    snum(m.height),
                    snum(m.depth)
                ));
                if self.opts.outline {
                    t.push_str(&format!(",\"outline\":\"{}\"", crate::json_str(&m.svg)));
                } else {
                    let mut diag = Diagnostic::new(
                        "scene_unsupported",
                        format!(
                            "typeset math `{}` is represented by its metrics only; \
                             pass the outline option to embed the glyphs",
                            line.s
                        ),
                    );
                    if let Some(sp) = &span {
                        diag = diag.at(sp.clone());
                    }
                    self.warnings.push(diag);
                }
            }
            // S13: the line's 0-based row in the author's stack (blank
            // rows included), so a consumer can re-stack the visible lines
            if let Some(c) = &line.color {
                let c = self.color(c, &span);
                t.push_str(&format!(",\"color\":\"{}\"", crate::json_str(&c)));
            }
            if let Some(c) = &line.stroke {
                let c = self.color(c, &span);
                t.push_str(&format!(",\"stroke\":\"{}\"", crate::json_str(&c)));
            }
            t.push_str(&format!(",\"row\":{row}"));
            t.push('}');
            parts.push(t);
        }
        // an all-blank stack (`box "" ""`) emits nothing: no `text`, hence
        // neither of the keys that ride with it
        if parts.is_empty() {
            return false;
        }
        // one write, so `text_center`/`text_rows` exist exactly when `text`
        // does: the centre the lines were laid out around (S12) — a consumer
        // placing the label as one block needs it, the baselines cannot give
        // it back — and the stack height in rows, blank ones included (S13,
        // the layout's n)
        self.out.push_str(&format!(
            ",\"text\":[{}],\"text_center\":{},\"text_rows\":{}",
            parts.join(","),
            spoint(center),
            lines.len()
        ));
        visible
    }
}

/// pic compass anchor from the halign/valign pair: which point of the ink box
/// the pic reference semantics pin (w = extends right of it, s = sits above …).
fn compass(halign: i8, valign: i8) -> &'static str {
    match (valign, halign) {
        (1, -1) => "sw",
        (1, 1) => "se",
        (1, _) => "s",
        (-1, -1) => "nw",
        (-1, 1) => "ne",
        (-1, _) => "n",
        (_, -1) => "w",
        (_, 1) => "e",
        _ => "c",
    }
}

fn scene_kind(sh: &Shape) -> &'static str {
    match sh {
        Shape::Box { .. } => "box",
        Shape::Circle { dot: true, .. } => "dot",
        Shape::Circle { .. } => "circle",
        Shape::Ellipse { .. } => "ellipse",
        Shape::Path { arrows, .. } if *arrows != Arrowheads::None => "arrow",
        Shape::Path { .. } => "line",
        Shape::Spline { .. } => "spline",
        Shape::Arc { .. } => "arc",
        Shape::Brace { .. } => "brace",
        Shape::Text { .. } => "text",
    }
}

fn block_depth(d: &Drawing, mut b: usize) -> usize {
    let mut depth = 0;
    while let Some(p) = d.blocks[b].parent {
        depth += 1;
        b = p;
        if depth > d.blocks.len() {
            break; // cycle guard; cannot happen with eval-built tables
        }
    }
    depth
}

/// `["blk0","blk2"]` — enclosing block ids, outermost first.
pub(crate) fn block_path_json(d: &Drawing, innermost: Option<usize>) -> String {
    let mut chain = Vec::new();
    let mut cur = innermost;
    while let Some(b) = cur {
        chain.push(b);
        cur = d.blocks[b].parent;
        if chain.len() > d.blocks.len() {
            break;
        }
    }
    chain.reverse();
    let mut s = String::from("[");
    for (i, b) in chain.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("\"blk{b}\""));
    }
    s.push(']');
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn scene_of(src: &str) -> Value {
        let d = crate::compile(src).expect("compile");
        let out = scene_json(&d, &SceneOptions::default());
        assert!(
            out.warnings.is_empty(),
            "unexpected warnings: {:?}",
            out.warnings
        );
        serde_json::from_str(&out.json).expect("scene JSON parses")
    }

    fn scene_with(src: &str, opts: &SceneOptions) -> (Value, Vec<Diagnostic>) {
        let d = crate::compile(src).expect("compile");
        let out = scene_json(&d, opts);
        (
            serde_json::from_str(&out.json).expect("scene JSON parses"),
            out.warnings,
        )
    }

    fn items(v: &Value) -> &Vec<Value> {
        v["items"].as_array().expect("items array")
    }

    #[test]
    fn text_with_markup_carries_what_is_seen_and_what_was_written() {
        // S17 (#493): `text` is the visible characters; `markup` rides only
        // when the string differs from them.
        let v = scene_of("box \"V<tspan font-size=\\\"70%\\\">o</tspan> &#945;\" \"plain\"");
        let lines = items(&v)[0]["text"].as_array().unwrap();
        assert_eq!(lines[0]["text"], "Vo α");
        assert_eq!(
            lines[0]["markup"],
            "V<tspan font-size=\"70%\">o</tspan> &#945;"
        );
        assert_eq!(lines[1]["text"], "plain");
        assert!(lines[1].get("markup").is_none());
    }

    #[test]
    fn header_carries_version_units_canvas_and_source() {
        let d = crate::compile("box").unwrap();
        let out = scene_json(
            &d,
            &SceneOptions {
                source: Some("fig.pic".into()),
                ..Default::default()
            },
        );
        let v: Value = serde_json::from_str(&out.json).unwrap();
        assert_eq!(v["scene"], 1);
        assert_eq!(v["units"], "in");
        assert_eq!(v["y_up"], true);
        assert_eq!(v["source"], "fig.pic");
        assert!(v["canvas"]["w"].as_f64().unwrap() > 0.0);
        assert!(v["canvas"]["origin"].as_array().unwrap().len() == 2);
    }

    #[test]
    fn vars_carry_user_values_at_f64_precision_and_builtins() {
        // B4: geo metadata round-trips exactly; built-ins show effective values
        let v = scene_of("geo_lon = -34.8811\nscale = 250\nbox");
        assert_eq!(v["vars"]["geo_lon"].as_f64().unwrap(), -34.8811_f64);
        assert_eq!(v["vars"]["scale"].as_f64().unwrap(), 250.0);
        // `scale = 250` rescales the dimension defaults (pic semantics)
        assert_eq!(v["vars"]["boxwid"].as_f64().unwrap(), 0.75 * 250.0);
        assert_eq!(v["vars"]["boxht"].as_f64().unwrap(), 0.5 * 250.0);
    }

    #[test]
    fn vars_hold_the_top_level_table_block_locals_stay_out() {
        // S14: `=` inside `[ ]` is block-local (as dpic), so it never reaches
        // the top-level `vars`; `:=` on an existing outer variable propagates.
        let v = scene_of("[ x = 3; box ]");
        assert!(v["vars"].get("x").is_none(), "block-local x leaked");
        let v = scene_of("x = 1\n[ x = 3; box ]");
        assert_eq!(v["vars"]["x"].as_f64().unwrap(), 1.0);
        let v = scene_of("x = 1\n[ x := 3; box ]");
        assert_eq!(v["vars"]["x"].as_f64().unwrap(), 3.0);
        // `if`/`for` bodies are not scopes
        let v = scene_of("if 1 then { y = 2 }\nfor i = 1 to 1 do { z = 4 }\nbox");
        assert_eq!(v["vars"]["y"].as_f64().unwrap(), 2.0);
        assert_eq!(v["vars"]["z"].as_f64().unwrap(), 4.0);
    }

    #[test]
    fn ids_match_source_order_and_z_matches_draw_order_with_behind() {
        // A3 at unit level: behind reorders z but never renumbers ids
        let v = scene_of("A: box at (0,0)\nB: box behind A at (2,0)\ncircle at (4,0)");
        let it = items(&v);
        let ids: Vec<&str> = it.iter().map(|i| i["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["s1", "s0", "s2"]); // B draws first (behind A)
        let zs: Vec<i64> = it.iter().map(|i| i["z"].as_i64().unwrap()).collect();
        assert_eq!(zs, [0, 1, 2]);
        assert_eq!(it[1]["label"], "A");
        assert_eq!(it[0]["label"], "B");
    }

    #[test]
    fn kinds_distinguish_line_arrow_dot() {
        let v = scene_of("line right\narrow right\ndot at (3,0)\ncircle at (4,0)");
        let kinds: Vec<&str> = items(&v)
            .iter()
            .map(|i| i["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["line", "arrow", "dot", "circle"]);
        // the dot keeps its solid black fill
        assert_eq!(items(&v)[2]["fill"]["color"], "#000000");
    }

    #[test]
    fn move_is_a_hidden_item_with_an_aligned_id() {
        let v = scene_of("box\nmove right 1\nbox");
        let it = items(&v);
        assert_eq!(it[1]["id"], "s1");
        assert_eq!(it[1]["kind"], "line");
        assert_eq!(it[1]["hidden"], true);
        assert!(it[0].get("hidden").is_none());
    }

    #[test]
    fn invisible_box_with_text_is_not_hidden_and_has_no_stroke() {
        let v = scene_of("box invis \"label\"");
        let it = &items(&v)[0];
        assert!(it.get("hidden").is_none());
        assert!(it.get("stroke").is_none());
        assert_eq!(it["text"][0]["text"], "label");
    }

    #[test]
    fn arrowhead_trims_the_shaft_and_keeps_the_tip_in_the_head() {
        let v = scene_of("arrow right 1");
        let it = &items(&v)[0];
        let pts = it["points"].as_array().unwrap();
        let end_x = pts[1][0].as_f64().unwrap();
        assert!(end_x < 1.0, "shaft end {end_x} should be pulled back");
        let head = &it["heads"][0];
        assert_eq!(head["at"], "end");
        assert_eq!(head["filled"], true);
        let tip = head["points"][1].as_array().unwrap();
        assert!((tip[0].as_f64().unwrap() - 1.0).abs() < 1e-9);
        assert!(tip[1].as_f64().unwrap().abs() < 1e-9);
    }

    #[test]
    fn style_descriptors_resolve_colors_dash_width_and_opacity() {
        let v = scene_of(
            "box fill 0.3 opacity 0.5\nline right dashed 0.1 thick 1.6 color rgb(255,140,0)\n\
             box shaded \"lightgreen\" at (3,0)\nbox gradient \"red\" \"blue\" gradientangle 90 at (5,0)\n\
             box hatch at (7,0)",
        );
        let it = items(&v);
        // pic gray: 0.3 → 77/255
        assert_eq!(it[0]["fill"]["color"], "#4d4d4d");
        assert_eq!(it[0]["opacity"].as_f64().unwrap(), 0.5);
        assert_eq!(it[1]["stroke"]["color"], "#ff8c00");
        assert_eq!(it[1]["stroke"]["width"].as_f64().unwrap(), 1.6);
        assert_eq!(it[1]["stroke"]["dash"]["kind"], "dashed");
        assert_eq!(it[1]["stroke"]["dash"]["len"].as_f64().unwrap(), 0.1);
        assert_eq!(it[2]["fill"]["color"], "#90ee90");
        let g = &it[3]["fill"]["gradient"];
        assert_eq!(g["angle"].as_f64().unwrap(), 90.0);
        assert_eq!(g["stops"][0]["color"], "#ff0000");
        assert_eq!(g["stops"][1]["color"], "#0000ff");
        let h = &it[4]["fill"]["hatch"];
        assert!(h["spacing"].as_f64().unwrap() > 0.0);
        assert_eq!(h["color"], "#000000");
    }

    #[test]
    fn irreducible_color_warns_scene_unsupported_with_span() {
        // B5: never silent — currentColor is valid SVG but has no hex form
        let (v, warnings) = scene_with("box outlined \"currentColor\"", &SceneOptions::default());
        assert_eq!(items(&v)[0]["stroke"]["color"], "currentColor");
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].kind, "scene_unsupported");
        assert_eq!(warnings[0].line, Some(1));
    }

    #[test]
    fn blocks_become_items_and_children_carry_paths() {
        let v = scene_of("K: [ box; N: [ circle ] with .w at last box.e ]\nbox with .nw at (0,-2)");
        let it = items(&v);
        // inner block first in the blocks table but outer item precedes in
        // the array (interleaved before its earliest child, outermost first)
        let kinds: Vec<&str> = it.iter().map(|i| i["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["block", "box", "block", "circle", "box"]);
        let outer = &it[0];
        assert_eq!(outer["label"], "K");
        let outer_id = outer["id"].as_str().unwrap();
        let inner = &it[2];
        assert_eq!(inner["label"], "N");
        assert_eq!(inner["block"][0], outer_id);
        // the box child belongs to the outer block, the circle to the inner
        assert_eq!(it[1]["block"].as_array().unwrap().len(), 1);
        assert_eq!(it[3]["block"].as_array().unwrap().len(), 2);
        // membership lists
        assert!(
            outer["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x == &it[1]["id"])
        );
        assert!(
            outer["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x.as_str() == Some(inner["id"].as_str().unwrap()))
        );
        assert!(
            inner["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x == &it[3]["id"])
        );
    }

    #[test]
    fn spline_cubics_match_the_svg_path_d() {
        // A5 (no flatten): scene cubics mapped through the documented
        // transform reproduce the SVG d numbers
        let src = "spline from (0,0) to (0.5,0.4) then to (1,0) then to (1.5,0.4)";
        let d = crate::compile(src).unwrap();
        let svg = crate::to_svg(&d);
        let v: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        let (w, h) = (
            v["canvas"]["w"].as_f64().unwrap(),
            v["canvas"]["h"].as_f64().unwrap(),
        );
        let _ = w;
        let ox = v["canvas"]["origin"][0].as_f64().unwrap();
        let oy = v["canvas"]["origin"][1].as_f64().unwrap();
        let to_px = |x: f64, y: f64| ((x + ox) * 96.0, (h - (y + oy)) * 96.0);

        let path = &items(&v)[0]["paths"][0];
        let mut expect: Vec<(f64, f64)> = Vec::new();
        let s = path["start"].as_array().unwrap();
        expect.push(to_px(s[0].as_f64().unwrap(), s[1].as_f64().unwrap()));
        for c in path["cubics"].as_array().unwrap() {
            for p in c.as_array().unwrap() {
                let p = p.as_array().unwrap();
                expect.push(to_px(p[0].as_f64().unwrap(), p[1].as_f64().unwrap()));
            }
        }

        let dline = svg
            .lines()
            .find(|l| l.contains("<path d=\"M"))
            .expect("spline path");
        let dstr = dline
            .split("d=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let nums: Vec<f64> = dstr
            .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .filter(|t| !t.is_empty())
            .map(|t| t.parse().unwrap())
            .collect();
        assert_eq!(nums.len(), expect.len() * 2, "point count: {dstr}");
        for (i, (ex, ey)) in expect.iter().enumerate() {
            assert!(
                (nums[2 * i] - ex).abs() < 2e-4 && (nums[2 * i + 1] - ey).abs() < 2e-4,
                "point {i}: svg ({},{}) vs scene ({ex},{ey})",
                nums[2 * i],
                nums[2 * i + 1]
            );
        }
    }

    #[test]
    fn flatten_polylines_stay_within_tolerance_of_the_cubics() {
        // A5 (flatten): Hausdorff distance polyline↔cubics ≤ tol
        let src = "spline from (0,0) to (0.5,0.6) then to (1,0) then to (1.8,0.6)\n\
                   arc from (3,0) to (3.6,0.6)";
        let d = crate::compile(src).unwrap();
        let tol = 1e-3;
        let exact: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        let flat: Value = serde_json::from_str(
            &scene_json(
                &d,
                &SceneOptions {
                    flatten: Some(tol),
                    ..Default::default()
                },
            )
            .json,
        )
        .unwrap();
        for (ei, fi) in items(&exact).iter().zip(items(&flat)) {
            let (Some(ep), Some(fp)) = (ei.get("paths"), fi.get("paths")) else {
                continue;
            };
            let ep = &ep[0];
            let poly: Vec<Point> = fp[0]["points"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| Point::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap()))
                .collect();
            assert!(poly.len() >= 2);
            // sample the exact cubics densely; every sample must be within
            // tol (+ slack) of the polyline
            let s = ep["start"].as_array().unwrap();
            let mut cur = Point::new(s[0].as_f64().unwrap(), s[1].as_f64().unwrap());
            for c in ep["cubics"].as_array().unwrap() {
                let pt = |k: usize| {
                    let p = c[k].as_array().unwrap();
                    Point::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap())
                };
                let (c1, c2, p3) = (pt(0), pt(1), pt(2));
                for k in 0..=100 {
                    let t = k as f64 / 100.0;
                    let u = 1.0 - t;
                    let q = cur * (u * u * u)
                        + c1 * (3.0 * u * u * t)
                        + c2 * (3.0 * u * t * t)
                        + p3 * (t * t * t);
                    let dmin = poly
                        .windows(2)
                        .map(|w| dist_to_segment(q, w[0], w[1]))
                        .fold(f64::INFINITY, f64::min);
                    assert!(
                        dmin <= tol + 2e-6,
                        "sample {q:?} is {dmin} from the polyline (> {tol})"
                    );
                }
                cur = p3;
            }
        }
    }

    #[test]
    fn scene_is_byte_deterministic() {
        let src = "B: box \"x\"\narrow\nC: circle dashed";
        let d = crate::compile(src).unwrap();
        let a = scene_json(&d, &SceneOptions::default()).json;
        let b = scene_json(&d, &SceneOptions::default()).json;
        assert_eq!(a, b);
    }

    #[test]
    fn scene_reports_the_whole_picture_rescale_factor() {
        // no rescale: 1
        let d = crate::compile("box wid 1").unwrap();
        let v: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        assert_eq!(v["rescale"], 1.0);
        // `.PS 3` on a 1.5in-wide box doubles the geometry (bbox incl. stroke
        // padding makes the exact factor slightly under 2): the factor equals
        // the ratio between the emitted width and the pre-rescale one, and
        // `vars` stay pre-rescale
        let d = crate::compile(".PS 3\nbox wid 1.5\nP: last box.e\n.PE").unwrap();
        let v: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        let f = v["rescale"].as_f64().unwrap();
        assert!(f > 1.9 && f < 2.0, "{f}");
        let w = v["items"][0]["w"].as_f64().unwrap();
        assert!((w - 1.5 * f).abs() < 1e-5, "w={w} f={f}");
        assert_eq!(v["vars"]["boxwid"], 0.75); // untouched by the rescale
        // the box starts at the origin, so its east edge is at 1.5 × factor
        let px = v["places"][0]["at"][0].as_f64().unwrap();
        assert!((px - 1.5 * f).abs() < 1e-5, "px={px} f={f}");
        // maxpswid clamps and reports < 1
        let d = crate::compile("maxpswid = 1\nbox wid 2 ht 0.5").unwrap();
        let v: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        let f = v["rescale"].as_f64().unwrap();
        assert!(f > 0.0 && f < 1.0, "{f}");
    }

    #[test]
    fn scene_carries_places_and_block_provenance() {
        let src = "define cell { [ box \"$1\" ] }\nK: cell(\"a\")\nP: K.e\n[ box; Q: (1, 1) ]";
        let d = crate::compile(src).unwrap();
        let v: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();

        // places: evaluation order, scene units, block path, span
        let places = v["places"].as_array().unwrap();
        assert_eq!(places.len(), 2);
        assert_eq!(places[0]["label"], "P");
        assert_eq!(places[0]["at"], serde_json::json!([0.75, 0]));
        assert!(places[0].get("block").is_none());
        assert_eq!(
            places[0]["span"],
            serde_json::json!({"line": 3, "col": 1, "end_col": 2})
        );
        assert_eq!(places[1]["label"], "Q");
        assert_eq!(places[1]["block"], serde_json::json!(["blk1"]));
        assert_eq!(places[1]["span"]["line"], 4);
        // the inline block's inner box sits at (1.5, 0)... Q is (1,1) in the
        // block's frame, which the block placement shifts right of K
        let q = places[1]["at"].as_array().unwrap();
        assert!(
            q[0].as_f64().unwrap() > 1.0 && q[1].as_f64().unwrap() == 1.0,
            "{q:?}"
        );

        // block items: the macro block names the user's call, the inline one
        // its `[`; the shape inside keeps pointing at the define body
        let blocks: Vec<&Value> = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "block")
            .collect();
        assert_eq!(blocks.len(), 2);
        let k = blocks.iter().find(|b| b["label"] == "K").unwrap();
        assert_eq!(
            k["span"],
            serde_json::json!({"line": 2, "col": 4, "end_col": 13})
        );
        assert_eq!(
            k["call"],
            serde_json::json!({"name": "cell", "args": ["\"a\""], "raw_args": [
                {"text": "\"a\"", "line": 2, "col": 9, "end_line": 2, "end_col": 12}
            ]})
        );
        let inline = blocks.iter().find(|b| b.get("label").is_none()).unwrap();
        assert_eq!(
            inline["span"],
            serde_json::json!({"line": 4, "col": 1, "end_col": 2})
        );
        assert!(inline.get("call").is_none());

        // a source without places still carries the (empty) array
        let d = crate::compile("box").unwrap();
        let v: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        assert_eq!(v["places"], serde_json::json!([]));
    }

    #[test]
    fn scene_version_bump_guard() {
        // B2: the emitted key vocabulary is pinned. If this test fails you
        // either added a key (append it here — same version) or renamed/
        // removed one (bump SCENE_VERSION and docs/scene.md together).
        let src = "geo = 1\nK: [ B: box \"t\" bold rotated 30 fill 0.2 opacity 0.5 ]\n\
                   arrow right dashed from K.e\nspline from (0,-1) right 0.5 then down 0.2 <->\n\
                   arc from (2,-1) to (2.5,-0.6) ->\ndot at (3,-1)\n\
                   box gradient \"red\" \"blue\" hatched at (4,0) link \"https://rpic.dev\"\n\
                   line right 0.3 dotted class \"x\"\nmove right 0.2\n\"standalone\" at (0,-2)\n\
                   define cell { [ box ] }\ncell(1)\nP: K.e";
        let d = crate::compile(src).unwrap();
        let out = scene_json(&d, &SceneOptions::default());
        let v: Value = serde_json::from_str(&out.json).unwrap();
        let mut keys = std::collections::BTreeSet::new();
        collect_keys(&v, &mut keys);
        let expect: std::collections::BTreeSet<String> = [
            "scene",
            "units",
            "y_up",
            "canvas",
            "w",
            "h",
            "margin",
            "top",
            "right",
            "bottom",
            "left",
            "origin",
            "vars",
            "items",
            "id",
            "kind",
            "z",
            "label",
            "block",
            "class",
            "link",
            "hidden",
            "at",
            "r",
            "rad",
            "points",
            "closed",
            "paths",
            "fillPoints",
            "fillPaths",
            "cubics",
            "start",
            "heads",
            "filled",
            "path",
            "stroke",
            "color",
            "width",
            "dash",
            "len",
            "gap",
            "fill",
            "gradient",
            "angle",
            "stops",
            "offset",
            "hatch",
            "spacing",
            "cross",
            "opacity",
            "text",
            "anchor",
            "font",
            "size",
            "family",
            "bold",
            "italic",
            "rotation",
            "math",
            "depth",
            "outline",
            "source",
            "items",
            // 0.13: named places + block provenance (same version, additive)
            "places",
            // 0.14: whole-picture rescale factor (additive)
            "rescale",
            // 0.15.1: the centre attached/standalone text is laid out around
            "text_center",
            // after 0.15.1: each text line's stack row + the stack height (S13)
            "row",
            "text_rows",
            // after 0.17.1: a text object's glyph fill / outline colour (S16)
            // ("color" is already listed; "stroke" is the shape key reused)
            "span",
            "line",
            "col",
            "end_col",
            "file",
            "call",
            "name",
            "args",
            // #425: the call's arguments as written (additive)
            "raw_args",
            "end_line",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        for k in &keys {
            assert!(
                expect.contains(k),
                "scene emitted unpinned key `{k}` — new field? append it to \
                 this test (same version); renamed/removed? bump SCENE_VERSION"
            );
        }
    }

    fn collect_keys(v: &Value, out: &mut std::collections::BTreeSet<String>) {
        match v {
            Value::Object(m) => {
                for (k, v) in m {
                    out.insert(k.clone());
                    // `vars` keys are variable names (data, not schema)
                    if k != "vars" {
                        collect_keys(v, out);
                    }
                }
            }
            Value::Array(a) => {
                for v in a {
                    collect_keys(v, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn json_all_bundle_merges_scene_warnings_and_plain_json_is_unchanged() {
        let src = "box color \"currentColor\"";
        let plain = crate::compile_json(src);
        assert!(!plain.contains("\"scene\""), "{plain}");
        assert!(!plain.contains("scene_unsupported"), "{plain}");
        let all = crate::compile_json_all_with_options(
            src,
            &crate::CompileOptions::default(),
            &SceneOptions::default(),
        );
        assert!(all.contains("\"scene\":{\"scene\":1"), "{all}");
        assert!(all.contains("scene_unsupported"), "{all}");
    }
}

#[cfg(test)]
mod review_regressions {
    //! Fixes from the branch review: each test is one confirmed finding.
    use super::*;
    use serde_json::Value;

    #[test]
    fn text_center_is_the_layout_centre_and_rides_only_with_text() {
        // S12: the centre the lines are laid out around, which the baselines
        // cannot give back (blank line, valign, halign)
        let d = crate::compile(
            "box \"\" \"below\" at (0,0)\nline from (0,0) to (2,0) \"mid\" above\n\
             box \"a\" ljust at (4,0)\nbox at (5,0)\narc from (2,-1) to (2.5,-0.5) \"q\"\n\
             \"free\" at (3,1)",
        )
        .unwrap();
        let v: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        let items = v["items"].as_array().unwrap();
        let tc = |i: usize| items[i].get("text_center").cloned();
        assert_eq!(tc(0), Some(serde_json::json!([0, 0])));
        assert_eq!(tc(1), Some(serde_json::json!([1, 0])));
        // `ljust … at P`: P is the box's west side (dpic), so its centre
        // — the layout centre — is half a box to the right
        assert_eq!(tc(2), Some(serde_json::json!([4.375, 0])));
        assert_eq!(tc(3), None, "no text, no centre");
        assert_eq!(v["rescale"], 1.0);
        assert_eq!(tc(5), Some(serde_json::json!([3, 1])));
        // the arc's text centre is its circle's centre (no `rad`: the chord
        // is a diameter), not a point on the path
        assert_eq!(tc(4), Some(serde_json::json!([2.25, -0.75])));
        // the baselines are offset from it, so it is not derivable from them
        assert_ne!(items[1]["text"][0]["at"][1], serde_json::json!(0));
        assert_eq!(items[0]["text"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn text_rows_place_visible_lines_in_the_authors_stack() {
        // S13: blank lines are not emitted, but `row`/`text_rows` say where
        // the visible ones sit — and agree with the drawn baselines
        let d = crate::compile(
            "box \"\" \"below\" at (0,0)\nbox \"above\" \"\" at (2,0)\n\
             box \"a\" \"\" \"c\" at (4,0)\nbox \"one\" at (6,0)\nbox at (8,0)",
        )
        .unwrap();
        let v: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        let items = v["items"].as_array().unwrap();
        let rows = |i: usize| -> Vec<u64> {
            items[i]["text"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["row"].as_u64().unwrap())
                .collect()
        };
        assert_eq!(rows(0), vec![1]);
        assert_eq!(items[0]["text_rows"], 2);
        assert_eq!(rows(1), vec![0]);
        assert_eq!(items[1]["text_rows"], 2);
        assert_eq!(rows(2), vec![0, 2]);
        assert_eq!(items[2]["text_rows"], 3);
        assert_eq!(rows(3), vec![0]);
        assert_eq!(items[3]["text_rows"], 1);
        assert!(items[4].get("text_rows").is_none(), "no text, no rows");
        // an all-blank stack emits no text at all, so neither key rides
        let d = crate::compile("box \"\" \"\"").unwrap();
        let v: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        let it = &v["items"][0];
        for k in ["text", "text_center", "text_rows"] {
            assert!(it.get(k).is_none(), "all-blank stack carries `{k}`: {it}");
        }
        // the drawn baselines agree: "below" sits under the centre, "above"
        // over it, and a/c are two line-skips apart around the centre
        let y = |i: usize, k: usize| items[i]["text"][k]["at"][1].as_f64().unwrap();
        assert!(y(0, 0) < 0.0, "below is drawn below the centre");
        assert!(y(1, 0) > 0.0, "above is drawn above the centre");
        let skip = y(2, 0) - y(2, 1);
        let one = y(1, 0) - y(0, 0); // one row apart (same font)
        assert!((skip - 2.0 * one).abs() < 1e-5, "{skip} vs 2×{one}"); // 6-dp output
    }

    #[test]
    fn huge_finite_coordinates_stay_valid_json() {
        // snum's ×1e6 rounding step used to overflow ~1.8e302 to a literal
        // `inf`, breaking every consumer's JSON.parse
        let d =
            crate::compile("maxpswid = 1e308\nmaxpsht = 1e308\nline from (0,0) to (1e305,1e305)")
                .unwrap();
        let out = scene_json(&d, &SceneOptions::default());
        let v: Value = serde_json::from_str(&out.json).expect("valid JSON");
        assert!(v["canvas"]["w"].as_f64().unwrap().is_finite());
    }

    #[test]
    fn degenerate_arcs_emit_schema_valid_paths() {
        // zero radius/sweep used to emit "cubics":[] (schema minItems 1)
        let d = crate::compile("arcrad = 0\narc").unwrap();
        let out = scene_json(&d, &SceneOptions::default());
        assert!(!out.json.contains("\"cubics\":[]"), "{}", out.json);
        let _: Value = serde_json::from_str(&out.json).unwrap();
    }

    #[test]
    fn two_point_line_fill_matches_the_svg() {
        // the SVG fills an open path only in its >2-point branch
        let d = crate::compile("line right 1 fill 0.3").unwrap();
        assert!(!crate::to_svg(&d).contains("polygon"), "svg paints no area");
        let out = scene_json(&d, &SceneOptions::default());
        let v: Value = serde_json::from_str(&out.json).unwrap();
        assert!(v["items"][0].get("fill").is_none(), "{}", out.json);
        // and an invisible filled 2-point line paints nothing at all
        let d = crate::compile("line right 1 invis fill 0.3").unwrap();
        let out = scene_json(&d, &SceneOptions::default());
        let v: Value = serde_json::from_str(&out.json).unwrap();
        assert_eq!(v["items"][0]["hidden"], true, "{}", out.json);
        // a 3-point filled path keeps its fill (the SVG paints it there)
        let d = crate::compile("line right 0.5 then up 0.5 fill 0.3").unwrap();
        let out = scene_json(&d, &SceneOptions::default());
        let v: Value = serde_json::from_str(&out.json).unwrap();
        assert_eq!(v["items"][0]["fill"]["color"], "#4d4d4d");
    }

    #[test]
    fn alpha_hex_passes_verbatim_with_a_warning() {
        let d = crate::compile("box outlined \"#ff000080\"").unwrap();
        let out = scene_json(&d, &SceneOptions::default());
        assert!(out.json.contains("\"color\":\"#ff000080\""), "{}", out.json);
        assert_eq!(out.warnings.len(), 1);
        assert_eq!(out.warnings[0].kind, "scene_unsupported");
    }

    #[test]
    fn vars_include_the_animation_caps() {
        let v: Value = serde_json::from_str(
            &scene_json(&crate::compile("box").unwrap(), &SceneOptions::default()).json,
        )
        .unwrap();
        assert!(v["vars"]["maxanimseconds"].as_f64().unwrap() > 0.0);
        assert!(v["vars"]["maxanimrepeat"].as_f64().unwrap() > 0.0);
    }
}

#[cfg(test)]
mod arc_head_regressions {
    //! Adversarial geometry audit: `minor_arc_cubics` must mirror SVG
    //! F.6.6.2 — when an arc piece's endpoints are farther apart than the
    //! diameter, the radius scales UP so the arc interpolates both endpoints.
    //! Clamping instead drew head wedges through NEITHER endpoint (up to
    //! 21 px off on `arc -> rad 0.1 wid 1 ht 0.2`).
    use super::*;
    use serde_json::Value;

    #[test]
    fn arc_head_cubics_interpolate_the_arc_tip() {
        // the worst audited repro: head wider than the arc's diameter
        let d = crate::compile("arc -> from (0,0) to (0.12,0.08) rad 0.1 wid 1 ht 0.2").unwrap();
        let v: Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        let head = &v["items"][0]["heads"][0];
        assert_eq!(head["at"], "end");
        let path = &head["path"];
        let mut vertices: Vec<(f64, f64)> = vec![(
            path["start"][0].as_f64().unwrap(),
            path["start"][1].as_f64().unwrap(),
        )];
        for c in path["cubics"].as_array().unwrap() {
            vertices.push((c[2][0].as_f64().unwrap(), c[2][1].as_f64().unwrap()));
        }
        // one of the wedge's arc pieces ends exactly at the arc tip (0.12, 0.08)
        let tip = (0.12, 0.08);
        let hit = vertices
            .iter()
            .any(|(x, y)| ((x - tip.0).powi(2) + (y - tip.1).powi(2)).sqrt() < 1e-6);
        assert!(hit, "head path must pass through the arc tip: {vertices:?}");
    }

    #[test]
    fn long_chord_minor_arc_interpolates_both_endpoints() {
        // chord (1,0)→(0,1) is √2 long; nominal radius 0.5 < half-chord —
        // F.6.6.2 scales to a semicircle through both endpoints
        let from = Point::new(1.0, 0.0);
        let to = Point::new(0.0, 1.0);
        let mut cubics = Vec::new();
        minor_arc_cubics(from, to, 0.5, true, &mut cubics);
        let end = cubics.last().unwrap()[2];
        assert!(end.dist(to) < 1e-9, "must end at `to`, got {end:?}");
        // and the first cubic starts from `from` (its handle leaves from it)
        let start_handle = cubics[0][0];
        assert!(start_handle.dist(from) < 1.0);
    }

    #[test]
    fn text_colour_rides_as_hex_on_the_line() {
        let d = crate::compile("ink = 0x2d3142\n\"a\" shaded ink\n\"b\" outlined \"red\"\n\"c\"\n")
            .unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&scene_json(&d, &SceneOptions::default()).json).unwrap();
        let items = v["items"].as_array().unwrap();
        assert_eq!(items[0]["text"][0]["color"], "#2d3142");
        assert!(items[0]["text"][0].get("stroke").is_none());
        assert_eq!(items[1]["text"][0]["stroke"], "#ff0000");
        assert!(items[1]["text"][0].get("color").is_none());
        assert!(items[2]["text"][0].get("color").is_none());
    }
}
