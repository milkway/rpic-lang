//! Abstract syntax tree for the pic language.
//!
//! Mirrors the structure of dpic's `grammar.txt`. The parser populates the
//! drawing core (pictures, primitives + attributes, positions, expressions,
//! blocks, assignments) plus the control constructs (`if`/`for`/`define`/
//! `print`/`exec`) used by the evaluator and macro preprocessor.

use crate::diagnostic::Span;
use crate::lexer::Spanned;
use crate::token::{
    Arrow, Color, Corner, Dir, EnvVar, Func1, Func2, LineType, Param, Prim, TextPos,
};

/// Macro definitions (name → body tokens), carried from parse to eval so that
/// `if`/`for` bodies can be expanded lazily along the executed path.
/// The macro table by name. Shared and copied on write: a snapshot (the
/// frame an `if`/`for` body keeps, the table a block starts from) is a
/// pointer copy, and only a `define`/`undef` pays for a new map.
pub type Macros = std::sync::Arc<MacroMap>;
/// The map behind [`Macros`].
pub type MacroMap = std::collections::HashMap<String, Vec<Spanned>>;

/// A deferred block of statements, kept as raw tokens until the branch/iteration
/// that contains it actually runs (so dead branches and recursive macro calls
/// are never parsed). Parsed on demand by the evaluator.
pub type Body = Vec<Spanned>;

/// A complete picture: optional `.PS <w> <h>` dimensions plus a list of elements.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: Option<Expr>,
    pub height: Option<Expr>,
    pub stmts: Vec<Stmt>,
    pub macros: Macros,
    /// Filesystem context for `copy "file"` includes (directory + policy);
    /// carried so eval-time deferred parsing resolves includes the same way.
    pub includes: IncludeCtx,
    /// troff passthrough lines (`.` in column 1, not `.PS`/`.PE`) set aside
    /// before lexing, in source order; carried to
    /// [`crate::ir::Drawing::passthrough`].
    pub passthrough: Vec<crate::ir::PassLine>,
    /// Line (1-based) of the first text before `.PS` that was not read and
    /// is more than a comment; reported as a `skipped_preamble` note.
    pub skipped_preamble: Option<u32>,
}

/// Policy for `copy "file"` filesystem includes. The default matches the CLI:
/// full access, absolute paths allowed. Embedders compiling untrusted source
/// should pick a restrictive policy. The embedded `copy "circuits"` library
/// is always available — it never touches the filesystem.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IncludePolicy {
    /// Resolve like the CLI: absolute paths allowed, no fence. (Default.)
    #[default]
    Unrestricted,
    /// Only files inside the base directory (canonicalized prefix check, so
    /// `..` and symlink escapes are rejected); absolute paths are errors.
    SandboxedToBase,
    /// No filesystem includes at all (the wasm behavior everywhere).
    Deny,
}

/// Where and how `copy "file"` includes resolve: the current directory (the
/// including file's own dir, which varies as includes nest) plus the fixed
/// [`IncludePolicy`] and its canonicalized fence root.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IncludeCtx {
    /// Directory relative includes resolve against; `None` when parsing has
    /// no filesystem context (WASM/bindings without `base`).
    pub dir: Option<std::path::PathBuf>,
    /// Policy applied to every filesystem include in this compilation.
    pub policy: IncludePolicy,
    /// Canonicalized sandbox root. Set when the policy is `SandboxedToBase`
    /// and the base directory canonicalizes; `None` under that policy means
    /// every filesystem include is denied (a fence that failed to resolve
    /// must fail closed).
    pub(crate) fence: Option<std::path::PathBuf>,
    /// The texts this compilation lexed, for recovering macro arguments
    /// as written. Shared by `child` contexts; reset per compilation.
    pub(crate) sources: crate::lexer::SourceTable,
    /// In-memory `copy` targets ([`crate::CompileOptions::files`]), looked
    /// up before the filesystem and under every policy.
    pub(crate) files: std::sync::Arc<Vec<(String, String)>>,
    /// What the embedder lets the source do beyond drawing.
    pub(crate) trust: Trust,
    /// Where each `copy` left for the evaluation was written: the
    /// directory its file name resolves against, by the name's token.
    /// Shared by `child` contexts.
    pub(crate) late: LateDirs,
}

/// See [`IncludeCtx::late`].
#[derive(Clone, Default)]
pub(crate) struct LateDirs(std::sync::Arc<std::sync::Mutex<LateDirMap>>);

/// The directory of each late `copy`, by its file-name token (unit, start).
type LateDirMap = std::collections::HashMap<(u32, u32), Option<std::path::PathBuf>>;

impl std::fmt::Debug for LateDirs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LateDirs")
    }
}

/// Bookkeeping, not identity (like the source table).
impl PartialEq for LateDirs {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// What a source may do beyond drawing (DECISIONS E5). Everything is off
/// unless the embedder turns it on, and the wasm build cannot turn `shell`
/// on at all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Trust {
    /// `sh "…"` runs its argument with the system shell.
    pub shell: bool,
    /// `command "…"` copies its argument into the SVG, unescaped.
    pub raw_output: bool,
}

impl IncludeCtx {
    /// The CLI behavior: resolve against `dir`, no restrictions.
    pub fn unrestricted(dir: Option<std::path::PathBuf>) -> Self {
        Self {
            dir,
            policy: IncludePolicy::Unrestricted,
            fence: None,
            sources: Default::default(),
            files: Default::default(),
            trust: Trust::default(),
            late: Default::default(),
        }
    }

    /// Build a context for `dir` under `policy`, canonicalizing the fence
    /// root for `SandboxedToBase` (fails closed if it cannot resolve).
    pub fn with_policy(dir: Option<std::path::PathBuf>, policy: IncludePolicy) -> Self {
        let fence = match policy {
            IncludePolicy::SandboxedToBase => {
                dir.as_deref().and_then(|d| std::fs::canonicalize(d).ok())
            }
            _ => None,
        };
        Self {
            dir,
            policy,
            fence,
            sources: Default::default(),
            files: Default::default(),
            trust: Trust::default(),
            late: Default::default(),
        }
    }

    /// A nested include's context: its own directory, same policy and fence.
    pub(crate) fn child(&self, dir: Option<std::path::PathBuf>) -> Self {
        Self {
            dir,
            policy: self.policy,
            fence: self.fence.clone(),
            sources: self.sources.clone(),
            files: self.files.clone(),
            trust: self.trust,
            late: self.late.clone(),
        }
    }

    /// Remember that the `copy` whose file name is the token at `src` was
    /// written in a file of this context's directory.
    pub(crate) fn keep_late_dir(&self, src: crate::lexer::SrcRange) {
        if src.unit != 0
            && let Ok(mut late) = self.late.0.lock()
        {
            late.insert((src.unit, src.start), self.dir.clone());
        }
    }

    /// The directory kept by [`Self::keep_late_dir`] for that token.
    pub(crate) fn late_dir(
        &self,
        src: crate::lexer::SrcRange,
    ) -> Option<Option<std::path::PathBuf>> {
        self.late
            .0
            .lock()
            .ok()?
            .get(&(src.unit, src.start))
            .cloned()
    }

    /// Give the context the in-memory `copy` targets of a compilation.
    pub(crate) fn with_trust(mut self, trust: Trust) -> Self {
        self.trust = trust;
        self
    }

    pub(crate) fn with_files(mut self, files: &[(String, String)]) -> Self {
        if !files.is_empty() {
            self.files = std::sync::Arc::new(files.to_vec());
        }
        self
    }

    /// The in-memory file `copy "fname"` names: the name as written, else
    /// the one whose name is the last component of `fname` (m4 output
    /// writes `copy "<dir>/dpictools.pic"` with whatever directory it was
    /// told). The first match wins.
    pub(crate) fn memory_file(&self, fname: &str) -> Option<&str> {
        let find = |n: &str| {
            self.files
                .iter()
                .find(|(name, _)| name == n)
                .map(|(_, text)| text.as_str())
        };
        find(fname).or_else(|| {
            let last = fname.rsplit(['/', '\\']).next()?;
            (last != fname).then(|| find(last)).flatten()
        })
    }
}

/// A label with an optional `[subscript]` suffix.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub name: String,
    pub subscript: Option<Expr>,
}

/// A top-level element.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// A drawn object, optionally labelled (`Start: box …`).
    Object {
        label: Option<Label>,
        object: Object,
    },
    /// `Label: position` — names a point without drawing.
    Place {
        label: Label,
        pos: Position,
        /// Span of the label token (for the named-place export).
        span: Option<Span>,
    },
    /// rpic extension: `Label: m(…)` on a macro call whose expansion does
    /// not start with an object or a position (a "flat" macro: assignments
    /// then several objects). The label names the group of objects the
    /// expansion draws, evaluated in place — no layout change (DECISIONS E3).
    LabelledCall {
        label: Label,
        body: Vec<Stmt>,
        /// Span of the label token.
        span: Option<Span>,
        /// The (outermost) macro call that was labelled.
        call_site: Option<std::sync::Arc<crate::lexer::CallSite>>,
    },
    /// One or more comma-separated assignments.
    Assign(Vec<Assignment>),
    /// A bare direction change (`up` / `down` / `left` / `right`).
    Direction(Dir),
    /// `{ … }` grouping block (local scope, no bounding object).
    Group(Vec<Stmt>),
    /// A dpic directive rpic accepts and does not carry out: `sh "…"` (no
    /// shell is run) or `command "…"` (no raw text is copied to the output).
    /// Evaluating it leaves a note (#481).
    Skipped {
        directive: &'static str,
        span: Option<Span>,
        /// Where the directive and its argument sit in the lexed text, so
        /// the argument can be read when the embedder trusts the source
        /// ([`Trust`]); the lexer itself skips it unread.
        src: crate::lexer::SrcRange,
        /// The arguments of the macro call the directive was written in,
        /// for the `$1` of its text.
        args: Option<std::sync::Arc<Vec<Vec<Spanned>>>>,
    },
    /// `copy "file"` left for the evaluation: the file was not there when
    /// the source was read, and the source may run the command that writes
    /// it (`sh "… > file"` then `copy "file"`, dpictools' `copythru`).
    Copy {
        name: String,
        span: Option<Span>,
        /// The file-name token, the key of the directory it resolves
        /// against ([`IncludeCtx::late_dir`]).
        src: crate::lexer::SrcRange,
    },
    /// rpic animation directive (extension; see [`Animate`]).
    // Boxed: `Animate` carries several `Place`s and is far larger than the
    // other variants (clippy::large_enum_variant).
    Animate(Box<Animate>),
    /// rpic extension: `animate scroll` — a timeline-level hint that the host
    /// should scrub the animation on scroll instead of autoplaying.
    AnimateScroll,
    /// rpic extension: `draggable <place> [inertia] [bounds <place>] [x|y]` —
    /// mark an object grabbable in the browser (GSAP Draggable). Interaction,
    /// not a timeline effect, so it is its own directive.
    Draggable(Draggable),
    /// rpic extension: `class <place> "name"` — append a CSS class to an
    /// already-drawn object's shape group (labels and ordinals both work).
    Class { target: Place, class: StringExpr },
    /// rpic extension: `link <place> "<url>"` — make an already-drawn object a
    /// hyperlink (its SVG shape group is wrapped in `<a href>`).
    Link { target: Place, url: StringExpr },
    /// rpic extension: `canvas from <pos> to <pos>` — fix the output page to
    /// the rectangle spanned by the two corners, independent of content, so
    /// the viewBox stays stable while objects move (visual editors).
    Canvas { from: Position, to: Position },
    /// `if <cond> then { … } [else { … }]`. Bodies are deferred raw tokens.
    If {
        cond: Expr,
        then_body: Body,
        else_body: Option<Body>,
    },
    /// `for v = from to to [by [*] step] do { … }`. Body is deferred raw tokens.
    For {
        var: String,
        subscript: Option<Expr>,
        from: Expr,
        to: Expr,
        by: Expr,
        /// `by *` multiplies instead of adds.
        mult: bool,
        body: Body,
    },
    /// `print …` (evaluated for diagnostics; no drawing effect).
    Print(PrintItem),
    /// `print "text" > "file"` (`>>` appends): the line goes to a file
    /// instead of the `print` stream. Written only for a source trusted to
    /// run commands ([`Trust::shell`]), as in dpic, whose safe mode refuses
    /// it.
    PrintTo {
        text: StringExpr,
        file: StringExpr,
        append: bool,
        span: Option<Span>,
    },
    /// `exec <string>` — evaluate generated pic source in the current state.
    Exec {
        command: StringExpr,
        arg_frame: Option<std::sync::Arc<Vec<Vec<Spanned>>>>,
    },
    /// `reset` (all) or `reset a, b, …` — restore environment variables.
    Reset(Vec<EnvVar>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PrintItem {
    Str(StringExpr),
    Expr(Expr),
    /// `print <position>` — printed as `(x,y)`, as dpic does.
    Pos(Position),
    /// An operand that reads both ways (`print A`, `print A+B`): a scalar
    /// when its names are variables, otherwise a position. Only the run
    /// knows which — a variable may be assigned inside an `if` or a `for`.
    ExprOrPos(Expr, Position),
}

/// A `draggable` interaction directive (rpic extension).
#[derive(Debug, Clone, PartialEq)]
pub struct Draggable {
    pub target: Place,
    /// `inertia` — throw with momentum (GSAP InertiaPlugin).
    pub inertia: bool,
    /// `bounds <place>` — constrain dragging to another object's box.
    pub bounds: Option<Place>,
    /// `x` / `y` — lock dragging to one axis (`None` = free).
    pub axis: Option<DragAxis>,
}

/// Axis lock for a `draggable` directive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragAxis {
    X,
    Y,
}

/// Granularity of the `type` effect's staggered reveal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeUnit {
    /// One tspan per character (default).
    Char,
    /// One tspan per whitespace-separated word.
    Word,
}

/// `animate <target> with "<effect>" [along <path>] [to <colour>] [for <dur>]
///   [at <t> | after <ref>] [delay <d>] [repeat <n>] [yoyo] [ease "<name>"]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Animate {
    pub target: Place,
    pub effect: StringExpr,
    pub effect_span: Option<Span>,
    pub duration: Option<Expr>,
    pub timing: Timing,
    pub delay: Option<Expr>,
    /// Object whose geometry the `move` effect follows (GSAP MotionPath).
    pub along: Option<Place>,
    /// Number of repeats after the first play (GSAP `repeat`): `-1` loops
    /// forever, `0`/absent plays once.
    pub repeat: Option<Expr>,
    /// Alternate direction on each repeat (GSAP `yoyo`).
    pub yoyo: bool,
    /// GSAP easing name overriding the per-effect default (e.g. `"elastic.out"`).
    pub ease: Option<StringExpr>,
    /// Target colour for the `highlight` effect (`to <colour>`); any rpic
    /// colour form (name, `rgb()`, `0xRRGGBB`).
    pub color: Option<StringExpr>,
    /// When the target is a block, fan the effect across its children with this
    /// per-child start offset in seconds (GSAP-style `stagger`).
    pub stagger: Option<Expr>,
    /// Play the effect as an exit (reverse: `.to()` the hidden state) rather
    /// than an entrance.
    pub out: bool,
    /// Direction the `slide` effect enters from (`from left`, …).
    pub slide_from: Option<Dir>,
    /// Target object the `morph` effect morphs into (`into B`).
    pub morph_into: Option<Place>,
    /// Split granularity for the `type` effect (`by word` / `by char`); `None`
    /// defaults to `Char`.
    pub type_unit: Option<TypeUnit>,
    /// Custom scramble charset for the `scramble` effect (`by "01"`); `None`
    /// defaults to the plugin's `upperCase`.
    pub scramble_chars: Option<StringExpr>,
    /// Oscillation count for the `wiggle` effect (`wiggles <n>`); `None`
    /// defaults to a few.
    pub wiggles: Option<Expr>,
    /// Start of the revealed segment for the `draw` effect, as a fraction of the
    /// stroke (`from 40%` → `0.4`); `None` starts at the beginning.
    pub draw_from: Option<Expr>,
    /// End of the revealed segment for the `draw` effect, as a fraction of the
    /// stroke (`to 60%` → `0.6`); `None` reaches the end.
    pub draw_to: Option<Expr>,
}

/// When an animation starts.
#[derive(Debug, Clone, PartialEq)]
pub enum Timing {
    /// After the previously declared animation ends (default).
    Sequential,
    /// At an absolute time (seconds).
    At(Expr),
    /// After the named object's animation ends.
    After(Place),
}

/// A single assignment `target op value`.
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    pub target: AssignTarget,
    pub op: AssignOp,
    pub value: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AssignTarget {
    Var(String, Option<Expr>),
    Env(EnvVar),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Set,      // =
    ColonSet, // :=
    Add,      // +=
    Sub,      // -=
    Mul,      // *=
    Div,      // /=
    Rem,      // %=
}

/// A drawable object: a base plus a chain of attributes.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub kind: ObjectKind,
    pub attrs: Vec<Attr>,
    /// Span of the statement's leading token (for per-object geometry export
    /// and future diagnostics).
    pub span: Option<Span>,
    /// The outermost macro call the leading token was expanded from, if any
    /// (block provenance; see [`crate::ir::BlockInfo::span`]).
    pub call_site: Option<std::sync::Arc<crate::lexer::CallSite>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObjectKind {
    Primitive(Prim),
    Block(Vec<Stmt>),
    /// `[]` empty-block reference.
    Empty,
    /// A bare quoted string places a text-only object.
    Text,
    /// rpic extension: a curly brace annotation between two points.
    Brace,
    /// rpic extension: a junction dot — a tiny solid circle (`dotrad`).
    Dot,
    /// `continue` — extend the previous line with another segment.
    Continue,
}

/// An object attribute (applied left to right).
#[derive(Debug, Clone, PartialEq)]
pub enum Attr {
    Dim(DimKind, Expr),
    Direction(Dir, Option<Expr>),
    /// A bare distance with no direction word (e.g. `move 1`): advance by this
    /// much along the prevailing direction.
    Dist(Expr, Option<Span>),
    /// `spline <expr> …`: the expression right after `spline` is a spline
    /// tension parameter (dpic semantics), NOT a distance.
    SplineTension(Expr),
    LineStyle(LineType, Option<Expr>),
    Chop(Option<Expr>),
    Fill(Option<Expr>),
    Arrowhead(Arrow, Option<Expr>),
    Then,
    Cw,
    Ccw,
    Same,
    Continue,
    Text(StringExpr),
    /// rpic extension: size a closed object to text declared before `fit`.
    Fit,
    /// rpic extension: hatch-filled closed regions.
    Hatch(HatchKind),
    /// rpic extension: hatch line angle in degrees.
    HatchAngle(Expr),
    /// rpic extension: hatch line spacing in pic units.
    HatchSep(Expr),
    /// rpic extension: hatch line width in points.
    HatchWidth(Expr),
    /// rpic extension: hatch line color (with its source span for diagnostics).
    HatchColor(StringExpr, Option<Span>),
    /// rpic extension: fill opacity, 0 = transparent and 1 = opaque.
    Opacity(Expr),
    /// rpic extension: two-stop linear gradient fill (`from`, `to` colors,
    /// each with its source span for diagnostics).
    Gradient(StringExpr, Option<Span>, StringExpr, Option<Span>),
    /// rpic extension: gradient angle in degrees, pic coordinates.
    GradientAngle(Expr),
    /// rpic extension: close a `line` path into a polygon.
    Close,
    TextPos(TextPos),
    From(Position),
    To(Position),
    At(Position),
    By(Position),
    With {
        anchor: WithAnchor,
        at: Position,
    },
    /// A colour attribute (`outlined`/`shaded`/`color`) with its source span.
    Color(Color, StringExpr, Option<Span>),
    /// rpic extension: draw this object below another already-placed object.
    Behind(Place),
    /// rpic extension: CSS class hook attached to this object's shape group.
    Class(StringExpr),
    /// rpic extension: hyperlink — the object's SVG shape group is wrapped in
    /// `<a href>` so clicking it navigates to the URL.
    Link(StringExpr),
    /// rpic extension (pikchr-flavoured): a lighter stroke — sets the object's
    /// line thickness to ⅔ of the current `linethick` (no value; the sugar for
    /// `thick (linethick*2/3)`, mirroring `thick <n>`).
    Thin,
    /// rpic extension: bold face for the preceding text string.
    Bold,
    /// rpic extension: italic face for the preceding text string.
    Italic,
    /// rpic extension: monospace family for the preceding text string.
    Mono,
    /// rpic extension: font family for the preceding text string.
    Font(StringExpr),
    /// rpic extension: font size in points for the preceding text string.
    FontSize(Expr),
    /// rpic extension: rotation in degrees (CCW) for the preceding string.
    Rotated(Expr),
    /// rpic extension: align the preceding string to the host segment's angle
    /// (pikchr `aligned`). Only linear objects have a segment; elsewhere inert.
    Aligned,
    /// rpic extension: pikchr `big`/`small` text size (sugar over `fontsize`);
    /// `true` = big (1.5×), `false` = small (0.7×) of the classic 11 pt.
    Sized(bool),
    /// rpic extension: relative cusp position for a `brace` object.
    BracePos(Expr),
    /// rpic extension: extra outward spacing between a `brace` cusp and label.
    BraceLabelOffset(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HatchKind {
    Single,
    Cross,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DimKind {
    Ht,
    Wid,
    Rad,
    Diam,
    Thick,
    Scaled,
}

/// The reference point on an object used by `with … at …`.
#[derive(Debug, Clone, PartialEq)]
pub enum WithAnchor {
    Corner(Corner),
    Pair(Expr, Expr),
    Place(Place),
    Plain,
}

/// A position (point) expression. Positions support full vector arithmetic
/// (dpic): `p + q`, `p - q`, `p * s`, `p / s` with the usual precedence.
#[derive(Debug, Clone, PartialEq)]
pub enum Position {
    /// Explicit `x , y`.
    Pair(Expr, Expr),
    /// A bare location.
    Place(Location),
    /// `frac [of the way] between A and B`.
    Between {
        frac: Box<Expr>,
        a: Box<Position>,
        b: Box<Position>,
        of_the_way: bool,
    },
    /// `p + q` / `p - q`.
    Sum(Sign, Box<Position>, Box<Position>),
    /// `p * s` (or `p / s` when `div`), scaling a position by a scalar.
    Scale(Box<Position>, Expr, bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Plus,
    Minus,
}

/// A point-valued location.
#[derive(Debug, Clone, PartialEq)]
pub enum Location {
    Place(Place),
    /// `( position )`.
    Paren(Box<Position>),
    /// `( position , position )` — x of the first, y of the second.
    ParenPair(Box<Position>, Box<Position>),
}

/// A named place in the drawing.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// A label, optionally subscripted.
    Name {
        name: String,
        subscript: Option<Box<Expr>>,
        /// Span of the reference (for eval-phase diagnostics).
        span: Option<Span>,
    },
    /// `last box`, `2nd last circle`, etc.
    Nth {
        count: Nth,
        obj: PrimObj,
        /// Span of the reference (for eval-phase diagnostics).
        span: Option<Span>,
    },
    /// `place . corner` (e.g. `A.ne`).
    Corner(Box<Place>, Corner),
    /// `corner of place` / `corner place` (e.g. `top of A`).
    CornerOf(Corner, Box<Place>),
    /// `place . place` (block sub-label, e.g. `B.A`).
    Member(Box<Place>, Box<Place>),
    Here,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Nth {
    Last,
    /// `count`-th object; `from_last` true for `… last`.
    Count(Box<Expr>, bool),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PrimObj {
    Prim(Prim),
    Brace,
    Block,
    Str(String),
    EmptyBrack,
    /// Untyped `last` / `Nth last` — the most recent object of any kind
    /// (e.g. `last.c`, `2nd last.n`). Used when no type keyword follows.
    Any,
}

/// A string-valued expression.
#[derive(Debug, Clone, PartialEq)]
pub enum StringExpr {
    Lit(String),
    Concat(Box<StringExpr>, Box<StringExpr>),
    Sprintf(Box<StringExpr>, Vec<Expr>),
    /// rpic extension: `rgb(r,g,b)` colour literal (components 0–255);
    /// evaluates to `#rrggbb`.
    Rgb(Box<[Expr; 3]>),
    /// rpic extension: a numeric colour in colour position (`shaded
    /// 0x1b5e20`, pikchr-style); evaluates to `#rrggbb`.
    ColorNum(Box<Expr>),
    /// dpic SVG-backend helper. rpic does not emit backend preamble text, so
    /// this evaluates to a harmless empty string.
    SvgFont(Vec<Expr>),
    Arg(u32),
}

/// A scalar (numeric / boolean) expression. pic treats booleans as numbers.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    /// A string operand, valid only as an operand of `==`/`!=` (pic compares
    /// strings for equality, e.g. the `"$1"==""` default-argument idiom).
    Str(StringExpr),
    /// Comma-separated array subscript, valid only inside `name[...]`.
    Index(Vec<Expr>),
    Var(String, Option<Box<Expr>>),
    Env(EnvVar),
    Unary(UnOp, Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Func1(Func1, Box<Expr>),
    Func2(Func2, Box<Expr>, Box<Expr>),
    Rand(Option<Box<Expr>>),
    /// `( name = expr )` — assign and yield the assigned value.
    Assign(String, Option<Box<Expr>>, Box<Expr>),
    /// `( sh "command" )` — run the command and yield what the shell
    /// returned (dpic; Circuit_macros' `svg_rot_init` tests it).
    Sh(Box<StringExpr>, Option<Span>),
    DotX(Location),
    DotY(Location),
    PlaceAttr(Place, Param),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Pos,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}
