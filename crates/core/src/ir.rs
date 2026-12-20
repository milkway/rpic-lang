//! Intermediate representation: the placed-primitive tree produced by the
//! evaluator and consumed by the render backends. All coordinates are absolute,
//! in pic units (inches), y pointing up.

use crate::diagnostic::Diagnostic;
use crate::geom::{Bbox, Point};

/// A fully evaluated drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub shapes: Vec<Shape>,
    /// Render layer per shape. Lower layers are emitted first; equal layers keep
    /// source order and shape ids stable.
    pub shape_layers: Vec<i32>,
    /// rpic extension: CSS class hook per shape, emitted on the shape's
    /// `<g id="sN">` group. Inert unless the host document styles it; `None`
    /// keeps the group byte-identical to classic output.
    pub shape_classes: Vec<Option<String>>,
    /// rpic extension: hyperlink per shape. When set, the shape's
    /// `<g id="sN">` group is wrapped in `<a href="…">` in the SVG output;
    /// raster/PDF backends ignore it (usvg flattens `<a>` to a group). `None`
    /// keeps the output byte-identical to classic pic.
    pub shape_links: Vec<Option<String>>,
    /// Source span of the statement that produced each shape (`None` for
    /// shapes without one). Drives the per-object geometry export; never
    /// affects rendering.
    pub shape_spans: Vec<Option<crate::diagnostic::Span>>,
    pub bbox: Bbox,
    /// Global `linethick` in points after picture-wide sizing, used only for
    /// dpic-style backend prelude padding. Per-shape strokes keep their own
    /// unscaled point thickness.
    pub prelude_thick: f64,
    /// Extra canvas whitespace in inches. This is an rpic extension inspired by
    /// Pikchr: it affects native backend framing only, not pic geometry.
    pub canvas_margin: CanvasMargin,
    /// rpic extension: a fixed page rectangle (`canvas from … to …`) in model
    /// space. When set, the SVG viewBox is derived from it instead of the
    /// content bounds; content outside is clipped by the viewBox.
    pub canvas: Option<Bbox>,
    pub anims: Vec<Anim>,
    /// rpic extension (`draggable`): objects the host should make interactively
    /// draggable (GSAP Draggable). Surfaced in the compile bundle as top-level
    /// `interactions`; empty for the vast majority of drawings.
    pub interactions: Vec<Interaction>,
    /// rpic extension (`animate scroll`): a timeline-level hint that the host
    /// should scrub the animation on scroll rather than autoplay. Surfaced in
    /// the compile bundle as top-level `scroll`; the host wires ScrollTrigger.
    pub anim_scroll: bool,
    /// Lines emitted by pic `print` statements, without trailing newlines.
    pub diagnostics: Vec<String>,
    /// troff passthrough lines from the source, in source order: lines with
    /// `.` in column 1 other than `.PS`/`.PE`. pic (and dpic) treat these as
    /// requests for the downstream formatter rather than pic statements, so
    /// they never affect the drawing; they are kept here for hosts that
    /// forward them or tools that need the non-pic lines.
    pub passthrough: Vec<PassLine>,
    /// Non-fatal compiler warnings for accepted but likely unintended input.
    pub warnings: Vec<Diagnostic>,
    /// Things the reader should know that are not problems: a dpic directive
    /// rpic accepted and did not carry out (`sh`, `command`; #481). Kept
    /// apart from `warnings` so that a source can be warning-clean and
    /// still say what it skipped.
    pub notes: Vec<Diagnostic>,
    /// Raw backend text from `command "…"`, present only when the embedder
    /// allowed it ([`crate::Trust::raw_output`]). Written to the SVG
    /// unescaped, in draw order.
    pub raw: Vec<RawText>,
    /// rpic scene extension: final values of the user's variables plus the
    /// pic built-ins (by their pic names), recorded at the end of eval.
    /// Read only by the scene export; never affects rendering. Note: the
    /// post-eval `.PS`/`maxps*` whole-picture rescale does not touch these.
    pub vars: Vec<(String, f64)>,
    /// rpic scene extension: the pic label each shape's statement carried
    /// (`L: box` → `Some("L")`), index-aligned with `shapes`.
    pub shape_labels: Vec<Option<String>>,
    /// rpic scene extension: innermost enclosing block per shape (an index
    /// into `blocks`), index-aligned with `shapes`. `None` = top level.
    pub shape_blocks: Vec<Option<usize>>,
    /// rpic scene extension: the flattened block structure (eval erases
    /// blocks otherwise). Inner blocks appear before their enclosing block.
    pub blocks: Vec<BlockInfo>,
    /// Named places (`Label: position` statements), one entry per evaluated
    /// statement in evaluation order — a statement in a loop or a macro body
    /// contributes one entry per execution, and a redefined label appears
    /// again. Never affects rendering.
    pub places: Vec<PlaceInfo>,
    /// rpic scene extension: the uniform factor the post-eval whole-picture
    /// rescale (`.PS <width> [<height>]`, then the `maxpswid`/`maxpsht`
    /// clamp) applied to the geometry — `1.0` when none acted. `vars` keep
    /// their pre-rescale values (classic pic semantics), so a consumer that
    /// relates a variable to the geometry (e.g. metres per inch) multiplies
    /// by this. Read only by the scene export; never affects rendering.
    pub rescale: f64,
}

/// A `[ … ]` block's identity in the flattened shape list (scene export).
#[derive(Debug, Clone, PartialEq)]
pub struct BlockInfo {
    /// The label the block statement carried (`B: [ … ]`), if any.
    pub label: Option<String>,
    /// Half-open range `[lo, hi)` of child shape indices.
    pub shapes: (usize, usize),
    /// Enclosing block, if nested.
    pub parent: Option<usize>,
    /// Where the block came from in the user's source: the outermost macro
    /// call that expanded to it (`name(args)`, see [`BlockInfo::call`]), or,
    /// for a block written inline, its opening `[`. Shapes inside a macro
    /// body keep spans that point into the `define`; this attributes the
    /// block to the line that asked for it. `None` only when unknown.
    pub span: Option<crate::diagnostic::Span>,
    /// The outermost macro call that produced the block, if any.
    pub call: Option<MacroCall>,
}

/// A macro invocation, as recorded for [`BlockInfo::call`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct MacroCall {
    /// The macro's name.
    pub name: String,
    /// The arguments as written at the call, one string per argument, in
    /// rpic's normalized token text (spacing follows the source; numbers
    /// print canonically).
    pub args: Vec<String>,
    /// The same arguments exactly as the author spelled them, index-aligned
    /// with `args`: `1e-9` stays `1e-9`, spacing, line continuations and
    /// quotes are kept.
    pub raw_args: Vec<RawArg>,
}

/// One macro-call argument as written (see [`MacroCall::raw_args`]).
/// Same shape as [`PassLine`]: text, a [`Span`](crate::diagnostic::Span)
/// from its start to its end, and the last line.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct RawArg {
    /// The source text from the argument's first token to its last,
    /// verbatim (inner whitespace, `\` line continuations and comments
    /// included, surrounding whitespace not); it may contain `\n`. Empty
    /// for an empty argument.
    pub text: String,
    /// Where `text` sits, relative to its own source unit (`span.file`:
    /// `None` = the user's input, `"circuits"` = the library, else the
    /// `copy` name as written): `span.line`/`span.col` (1-based, in chars)
    /// where it starts, `span.end_col` just past its last char, on
    /// `end_line`. An empty argument sits just past the `(` or `,` that
    /// precedes it (`col == end_col`).
    pub span: crate::diagnostic::Span,
    /// The line `text` ends on: `span.line` unless it spans lines.
    pub end_line: u32,
}

/// A named place: the point a `Label: position` statement defines.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaceInfo {
    /// The label as resolved, subscripts included (`P[2]`).
    pub label: String,
    /// Absolute position in pic units, in the same frame as the shapes: after
    /// block placement and after the whole-picture `.PS <width>` /
    /// `maxpswid`/`maxpsht` rescale.
    pub at: Point,
    /// Innermost enclosing block (an index into [`Drawing::blocks`]) when the
    /// statement ran inside `[ … ]`. A block with no shapes of its own and no
    /// inner blocks gets no `blocks` entry, so its places name the nearest
    /// enclosing block that has one (or `None`).
    pub block: Option<usize>,
    /// Span of the statement's label, when known.
    pub span: Option<crate::diagnostic::Span>,
}

/// A troff passthrough line (see [`Drawing::passthrough`]).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PassLine {
    /// The line as written, leading `.` included, without its line ending.
    /// A request continued by column-1 `+` lines (the troff convention for
    /// "same logical line") holds all of them, joined by `\n`.
    pub text: String,
    /// Where it sits in the user's source: column 1 of its first line
    /// (`span.line`) to the end of its last line (`span.end_col`, on
    /// `end_line`).
    pub span: crate::diagnostic::Span,
    /// The entry's last line: `span.line` unless `+` continuation lines
    /// follow it.
    pub end_line: u32,
}

/// Extra whitespace around the rendered canvas, in internal inches.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CanvasMargin {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

impl CanvasMargin {
    pub fn horizontal(self) -> f64 {
        self.left + self.right
    }

    pub fn vertical(self) -> f64 {
        self.top + self.bottom
    }

    pub fn scale_by(&mut self, factor: f64) {
        self.top *= factor;
        self.right *= factor;
        self.bottom *= factor;
        self.left *= factor;
    }
}

/// A resolved animation entry. `shape` indexes into [`Drawing::shapes`]; the
/// SVG backend gives that shape the id `s{shape}` so the player can target it.
#[derive(Debug, Clone, PartialEq)]
pub struct Anim {
    pub shape: usize,
    pub effect: String,
    /// Absolute start time in seconds.
    pub start: f64,
    pub duration: f64,
    /// GSAP `repeat`: `-1` loops forever, `0` plays once.
    pub repeat: i64,
    /// GSAP `yoyo`: alternate direction each repeat.
    pub yoyo: bool,
    /// GSAP easing name overriding the per-effect default, if given.
    pub ease: Option<String>,
    /// For the `move` effect: index of the shape whose geometry to follow.
    /// The SVG backend gives it the id `s{path}`, the MotionPath target.
    pub path: Option<usize>,
    /// For the `highlight` effect: the CSS target colour (`to <colour>`).
    pub color: Option<String>,
    /// Play as an exit (reverse) rather than an entrance.
    pub out: bool,
    /// For the `slide` effect: the direction it enters from
    /// (`"left"`/`"right"`/`"up"`/`"down"`).
    pub from: Option<String>,
    /// For the `morph` effect: index of the shape whose geometry to morph into.
    /// The SVG backend gives it the id `s{morph}`, the MorphSVG target.
    pub morph: Option<usize>,
    /// For the `type` effect: split the label by whole words (`by word`) rather
    /// than by character. The SVG backend wraps each unit in a `.rpic-ch` tspan
    /// the player staggers.
    pub type_word: bool,
    /// For the `scramble` effect: a custom scramble charset (`by "01"`); `None`
    /// uses the plugin's `upperCase`. Present in the manifest only when set.
    pub scramble_chars: Option<String>,
    /// For the `wiggle` effect: the oscillation count (`wiggles <n>`); `None`
    /// lets the player default it. Present in the manifest only when set.
    pub wiggles: Option<i64>,
    /// For the `draw` effect: reveal only the `[from,to]` sub-segment of the
    /// stroke, as fractions in `[0,1]` (`draw from 40% to 60%`). Each rides the
    /// manifest only when set; absent means the segment's natural endpoint.
    pub draw_from: Option<f64>,
    pub draw_to: Option<f64>,
}

/// A `draggable` interaction (rpic extension): the host makes shape `s{shape}`
/// grabbable via GSAP Draggable. Interaction, not a timeline effect, so it
/// rides its own `interactions` manifest, not `animations`.
#[derive(Debug, Clone, PartialEq)]
pub struct Interaction {
    pub shape: usize,
    /// Throw with momentum (GSAP InertiaPlugin).
    pub inertia: bool,
    /// Constrain dragging to another shape's box (`s{bounds}`).
    pub bounds: Option<usize>,
    /// Axis lock: `"x"` or `"y"`; `None` drags freely.
    pub axis: Option<&'static str>,
}

/// Line dash style.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Dash {
    #[default]
    Solid,
    /// Dash/gap base length in inches.
    Dashed(f64),
    /// Explicit dot spacing in inches; `None` means dpic's stroke-relative default.
    Dotted(Option<f64>),
}

/// Fill specification.
#[derive(Debug, Clone, PartialEq)]
pub enum Fill {
    /// Gray level, pic convention: 0 = black, 1 = white.
    Gray(f64),
    /// A named/explicit color.
    Color(String),
}

/// Hatch fill pattern.
#[derive(Debug, Clone, PartialEq)]
pub struct Hatch {
    pub cross: bool,
    /// Line angle in degrees, measured in pic coordinates.
    pub angle: f64,
    /// Distance between hatch lines in inches.
    pub sep: f64,
    /// Hatch stroke width in points.
    pub width: f64,
    pub color: String,
}

/// Two-stop linear gradient fill (rpic extension, PSTricks-inspired).
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub from: String,
    pub to: String,
    /// Angle in degrees, measured in pic coordinates: 0 = left to right,
    /// 90 = bottom to top (matching how `hatchangle` measures).
    pub angle: f64,
}

/// Visual style shared by all shapes.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    /// Stroke color (CSS), or `None` to use the default.
    pub stroke: Option<String>,
    pub fill: Option<Fill>,
    pub hatch: Option<Hatch>,
    pub gradient: Option<Gradient>,
    /// Fill opacity, applied only to filled or hatched regions.
    pub fill_opacity: Option<f64>,
    /// Whether open paths/splines/arcs should emit a filled area. `color` on an
    /// open object only changes the stroke; `fill` and `shaded` fill.
    pub fill_open: bool,
    pub dash: Dash,
    /// Stroke thickness in points; `None` = backend default.
    pub thick: Option<f64>,
    /// Invisible (used by `move` and `invis`): geometry is still available for
    /// placement and anchors, but is not drawn.
    pub invis: bool,
    /// Invisible geometry that still contributes to output bounds. Dpic uses
    /// this for `move`; explicit `invis` helpers remain bounds-neutral.
    pub invis_bounds: bool,
    /// Arrowhead dimensions in inches (`arrowht`/`arrowwid`), used when this
    /// shape carries arrowheads.
    pub arrow_ht: f64,
    pub arrow_wid: f64,
    /// Filled (solid triangle, `arrowhead=2`) vs open (two strokes,
    /// `arrowhead=0`).
    pub arrow_filled: bool,
    /// dpic's arrowhead type 3 (`arrowhead = 3`, `line -> 3`): the filled
    /// head with a notched back. Implies `arrow_filled`.
    pub arrow_notched: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            stroke: None,
            fill: None,
            hatch: None,
            gradient: None,
            fill_opacity: None,
            fill_open: false,
            dash: Dash::Solid,
            thick: None,
            invis: false,
            invis_bounds: false,
            arrow_ht: 0.1,
            arrow_wid: 0.05,
            arrow_filled: true,
            arrow_notched: false,
        }
    }
}

/// Which ends of a path carry an arrowhead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Arrowheads {
    #[default]
    None,
    Start,
    End,
    Both,
}

/// A line of attached text with placement hints.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    pub s: String,
    /// rpic `texlabels` extension: when set, this line is a typeset math
    /// formula and `s` keeps the original literal for fallback/diagnostics.
    pub math: Option<crate::math::MathSpan>,
    /// horizontal: -1 = ljust, 0 = center, +1 = rjust.
    pub halign: i8,
    /// vertical: +1 = above, 0 = center, -1 = below.
    pub valign: i8,
    /// Extra text-position offset in inches (`textoffset`).
    pub text_offset: f64,
    /// rpic extension: bold face (`bold`).
    pub bold: bool,
    /// rpic extension: italic face (`italic`).
    pub italic: bool,
    /// rpic extension: font family — `Some("monospace")` from `mono`, or the
    /// family given to `font "…"`. `None` follows the root `<svg>` family.
    pub family: Option<String>,
    /// rpic extension: explicit size in points (`fontsize`); `None` keeps
    /// classic sizing (11 pt attached, height-derived standalone).
    pub size_pt: Option<f64>,
    /// rpic extension: rotation in degrees, CCW (`rotated`); applied about
    /// the line's anchor point in the SVG.
    pub rotate: Option<f64>,
    /// rpic extension: `aligned` — rotate to the host segment's angle. Set
    /// during text collection; the linear-object eval resolves it into
    /// `rotate` once the segment's start/end are known.
    pub aligned: bool,
    /// Text (glyph fill) colour, CSS: a standalone text's `shaded c` or
    /// `colored c` (dpic semantics). `None` = the backend default (black).
    pub color: Option<String>,
    /// Glyph outline colour, CSS: a standalone text's `outlined c` or
    /// `colored c`. `None` = no outline stroke.
    pub stroke: Option<String>,
}

/// Classic label size in points — the baseline `fontsize` scales against.
pub(crate) const FONT_PT_CLASSIC: f64 = 11.0;

// ---- shared text metrics (#291) ---------------------------------------------
// The single source of truth for label sizing, consumed by BOTH the evaluator
// (layout/canvas bbox) and the SVG backend (rendered ink bounds). They must
// agree, or label bounds silently desync from label geometry — keep any font
// sizing change here, never in a per-module copy.

/// dpic's x-height : em ratio.
pub(crate) const DP_TEXT_RATIO: f64 = 0.66;
/// The classic label em in inches (11 pt at 72 pt/in).
pub(crate) const TEXT_EM_IN: f64 = FONT_PT_CLASSIC / 72.0;
/// Estimated average glyph advance, as a fraction of the em.
pub(crate) const TEXT_CHAR_W_RATIO: f64 = 0.6;
/// Line height, as a fraction of the em.
pub(crate) const TEXT_LINE_H_RATIO: f64 = 1.2;

/// The x every line of a text OBJECT is written at (dpic): one x for all its
/// strings, each keeping its own anchor. The object's box is centred on
/// `at.x + shift_x` (justification moves it, see `text_obj`); the first
/// string decides where in that box the lines hang: left edge for `ljust`,
/// right edge for `rjust`, the centre otherwise. With no `wid` the three
/// are one point.
pub(crate) fn standalone_text_x(at_x: f64, shift_x: f64, w: f64, lines: &[TextLine]) -> f64 {
    let k = match lines.first().map(|l| l.halign) {
        Some(-1) => -1.0,
        Some(1) => 1.0,
        _ => 0.0,
    };
    at_x + shift_x + k * w.abs() / 2.0
}

/// Divisor that turns a text stack's height into its line skip
/// (`lineskip = h / v`): the first line counts its x-height share
/// (`DP_TEXT_RATIO`), every further line its full em scaled by that line's
/// fontsize factor. For unsized lines this is the classic `n - 1 + 0.66`; a
/// `small` sublabel under a free 11 pt name counts 0.7, so the name keeps its
/// 11 pt instead of shrinking to fit a full-height slot (#466). The first line
/// is never scaled: a single sized free line still centres on its own em.
pub(crate) fn stack_divisor(lines: &[TextLine]) -> f64 {
    DP_TEXT_RATIO + lines.iter().skip(1).map(|l| l.height_factor()).sum::<f64>()
}

impl TextLine {
    /// Width scale vs. the classic 11 pt regular estimate: explicit
    /// `fontsize` scales linearly; bold glyphs run ~5% wider.
    pub(crate) fn width_factor(&self) -> f64 {
        let size = self.size_pt.map_or(1.0, |pt| pt / FONT_PT_CLASSIC);
        let weight = if self.bold { 1.05 } else { 1.0 };
        size * weight
    }

    /// Height scale (explicit `fontsize` vs. classic 11 pt).
    pub(crate) fn height_factor(&self) -> f64 {
        self.size_pt.map_or(1.0, |pt| pt / FONT_PT_CLASSIC)
    }

    /// Estimated ink width in inches: a math span's measured width, or
    /// chars × average advance × the size/weight factor — the one estimator
    /// behind the evaluator's layout bbox and the SVG backend's ink bounds.
    pub(crate) fn ink_width_in(&self) -> f64 {
        match &self.math {
            Some(m) => m.width,
            None => {
                // A string with markup (#493) is as wide as what it shows.
                let units = if crate::textmarkup::may_have_markup(&self.s) {
                    crate::textmarkup::parse(&self.s).units
                } else {
                    self.s.chars().count() as f64
                };
                units * TEXT_CHAR_W_RATIO * TEXT_EM_IN * self.width_factor()
            }
        }
    }
}

/// A piece of raw backend text and where it goes: just before the shape
/// with index `before` (after the last shape when `before` is their count).
#[derive(Debug, Clone, PartialEq)]
pub struct RawText {
    pub before: usize,
    pub text: String,
}

/// A placed drawing primitive.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Box {
        c: Point,
        w: f64,
        h: f64,
        rad: f64,
        style: Style,
        text: Vec<TextLine>,
    },
    Circle {
        c: Point,
        r: f64,
        /// rpic `dot` primitive marker: geometry is plain circle machinery
        /// (dotrad default, gray-0 fill) but the scene export reports
        /// `kind: "dot"`. Rendering ignores it.
        dot: bool,
        style: Style,
        text: Vec<TextLine>,
    },
    Ellipse {
        c: Point,
        w: f64,
        h: f64,
        style: Style,
        text: Vec<TextLine>,
    },
    /// Straight polyline (line / arrow / move).
    Path {
        pts: Vec<Point>,
        /// rpic extension: this path was closed with the `close` attribute.
        closed: bool,
        arrows: Arrowheads,
        style: Style,
        text: Vec<TextLine>,
    },
    Spline {
        pts: Vec<Point>,
        /// dpic spline tension. `None` = the classic pic quadratic B-spline
        /// (straight first/last half-segments, tangent at segment midpoints);
        /// `Some(t)` = dpic's tensioned cubic spline through `t`.
        tension: Option<f64>,
        arrows: Arrowheads,
        style: Style,
        text: Vec<TextLine>,
    },
    Arc {
        c: Point,
        r: f64,
        /// start and end angles in radians.
        a0: f64,
        a1: f64,
        cw: bool,
        arrows: Arrowheads,
        style: Style,
        text: Vec<TextLine>,
    },
    Brace {
        a: Point,
        b: Point,
        cubics: Vec<[Point; 4]>,
        label_at: Point,
        style: Style,
        text: Vec<TextLine>,
    },
    Text {
        at: Point,
        text: Vec<TextLine>,
        bbox: Bbox,
        w: f64,
        h: f64,
        standalone: bool,
        /// From `at` to the centre of the object's own box (`w` × `h`):
        /// zero unless justification moved the object (dpic). The ink is
        /// drawn from `at`; the page fit measures the box.
        shift: Point,
    },
}

impl Shape {
    /// Whether the shape paints anything. `false` for `move`/`invis` helpers
    /// (their `style.invis` is set) and empty text. Used by `animate … stagger`
    /// to fan only across a block's visible children, skipping spines.
    pub fn is_visible(&self) -> bool {
        match self {
            Shape::Box { style, .. }
            | Shape::Circle { style, .. }
            | Shape::Ellipse { style, .. }
            | Shape::Path { style, .. }
            | Shape::Spline { style, .. }
            | Shape::Arc { style, .. }
            | Shape::Brace { style, .. } => !style.invis,
            Shape::Text { text, .. } => !text.is_empty(),
        }
    }
}
