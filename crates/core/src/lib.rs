//! rpic-core — engine for the `pic` picture-drawing language.
//!
//! Pipeline: source → [`lexer`] → [`parser`] → [`ast`] → [`eval`] → placed
//! primitives ([`ir`]) → render backends ([`svg`]; PNG/PDF live in
//! `rpic-render`). The CLI and WASM wrappers drive it.
//!
//! What a source may reach is the caller's to set: `copy "file"` reads the
//! filesystem under [`IncludePolicy`] (unrestricted by default — fence it
//! for a source you do not trust), and `sh` / raw `command` output run only
//! with the matching [`Trust`] permission, off by default.
//!
//! Note: [`eval`] is the pic-language *interpreter* — a safe walker over a typed
//! expression/geometry tree. Without [`Trust::shell`] it executes no code.

pub mod ast;
pub mod color;
pub mod diagnostic;
pub mod eval;
pub mod geom;
pub mod ir;
pub mod lexer;
pub mod m4;
mod math;
pub mod parser;
pub mod scene;
pub mod svg;
mod textmarkup;
pub mod token;
pub mod vars;

pub use ast::{IncludeCtx, IncludePolicy, Trust};
pub use diagnostic::{CompileError, Diagnostic, Span};
pub use eval::{EvalError, EvalLimits, eval, eval_with_limits};
pub use ir::Drawing;
pub use lexer::{LexError, lex};
pub use m4::M4Options;
pub use math::{MathSpan, set_math_renderer};
pub use parser::{ParseError, parse, parse_in_dir, parse_with_prelude};
pub use scene::{SCENE_VERSION, SceneOptions, SceneOutput, scene_json};
pub use svg::to_svg;
pub use token::Token;

/// Bundled native circuit-element library (the `define` dialect). Prepend it to
/// source to use `resistor`, `capacitor`, … See `std/circuits.pic`.
pub const CIRCUITS: &str = include_str!("std/circuits.pic");

/// Compile pic source into a placed-primitive [`Drawing`].
pub fn compile(src: &str) -> Result<Drawing, String> {
    compile_in_dir(src, None)
}

/// Compile pic source, resolving `copy "file"` includes relative to `base`.
pub fn compile_in_dir(src: &str, base: Option<&std::path::Path>) -> Result<Drawing, String> {
    let picture = parser::parse_in_dir(src, base).map_err(|e| e.to_string())?;
    eval(&picture).map_err(|e| e.to_string())
}

/// Compile pic source directly to an SVG string.
pub fn render_svg(src: &str) -> Result<String, String> {
    Ok(to_svg(&compile(src)?))
}

/// Render pic source to SVG, resolving `copy "file"` includes relative to `base`.
pub fn render_svg_in_dir(src: &str, base: Option<&std::path::Path>) -> Result<String, String> {
    Ok(to_svg(&compile_in_dir(src, base)?))
}

/// Build the JSON animation manifest array (`[{id,effect,start,duration},…]`)
/// for an already-compiled drawing.
pub fn animations_json(d: &Drawing) -> String {
    let mut s = String::from("[");
    for (i, a) in d.anims.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        // Only the always-present keys are emitted for a plain animation; the
        // optional repeat/yoyo/ease/path/color keys ride along only when set,
        // so manifests that don't use them stay byte-identical.
        s.push_str(&format!(
            "{{\"id\":\"s{}\",\"effect\":\"{}\",\"start\":{},\"duration\":{}",
            a.shape,
            json_str(&a.effect),
            a.start,
            a.duration
        ));
        if a.repeat != 0 {
            s.push_str(&format!(",\"repeat\":{}", a.repeat));
        }
        if a.yoyo {
            s.push_str(",\"yoyo\":true");
        }
        if let Some(ease) = &a.ease {
            s.push_str(&format!(",\"ease\":\"{}\"", json_str(ease)));
        }
        if let Some(path) = a.path {
            s.push_str(&format!(",\"path\":\"s{path}\""));
        }
        if let Some(color) = &a.color {
            s.push_str(&format!(",\"color\":\"{}\"", json_str(color)));
        }
        if a.out {
            s.push_str(",\"out\":true");
        }
        if let Some(from) = &a.from {
            s.push_str(&format!(",\"from\":\"{}\"", json_str(from)));
        }
        if let Some(morph) = a.morph {
            s.push_str(&format!(",\"morph\":\"s{morph}\""));
        }
        if a.type_word {
            s.push_str(",\"unit\":\"word\"");
        }
        if let Some(chars) = &a.scramble_chars {
            s.push_str(&format!(",\"chars\":\"{}\"", json_str(chars)));
        }
        if let Some(wiggles) = a.wiggles {
            s.push_str(&format!(",\"wiggles\":{wiggles}"));
        }
        if let Some(from) = a.draw_from {
            s.push_str(&format!(",\"drawFrom\":{}", json_num(from)));
        }
        if let Some(to) = a.draw_to {
            s.push_str(&format!(",\"drawTo\":{}", json_num(to)));
        }
        s.push('}');
    }
    s.push(']');
    s
}

/// Build the JSON per-object geometry array: one entry per emitted
/// `<g id="sN">` group, with the shape kind, its bbox in SVG user units
/// (`null` for invisible shapes), the object's `link` URL when one was set,
/// and — when known — the source span of the statement that produced it
/// (`file` follows the same convention as diagnostics: absent = user input,
/// `"circuits"` = the `-c` library, else the `copy` include name).
pub fn objects_json(d: &Drawing) -> String {
    let geoms = svg::object_geometries(d);
    let mut s = String::from("[");
    for (i, g) in geoms.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{{\"id\":\"s{}\",\"kind\":\"{}\"", i, g.kind));
        match g.bbox {
            Some((x, y, w, h)) => s.push_str(&format!(
                ",\"bbox\":{{\"x\":{},\"y\":{},\"w\":{},\"h\":{}}}",
                json_num(x),
                json_num(y),
                json_num(w),
                json_num(h)
            )),
            None => s.push_str(",\"bbox\":null"),
        }
        if let Some(link) = d.shape_links.get(i).and_then(|l| l.as_deref()) {
            s.push_str(&format!(",\"link\":\"{}\"", json_str(link)));
        }
        if let Some(span) = d.shape_spans.get(i).and_then(|s| s.as_ref()) {
            s.push_str(&format!(
                ",\"line\":{},\"col\":{},\"end_col\":{}",
                span.line, span.col, span.end_col
            ));
            if let Some(f) = &span.file {
                s.push_str(&format!(",\"file\":\"{}\"", json_str(f)));
            }
        }
        s.push('}');
    }
    s.push(']');
    s
}

/// Build the JSON `places` array: one entry per `Label: position` statement
/// ([`Drawing::places`]), in evaluation order, with the point in SVG user
/// units — the same frame as the `objects` bboxes — and the label's source
/// span (same `line`/`col`/`end_col`/`file` convention as `objects`).
/// A place defined inside `[ … ]` also carries `block`: the enclosing block
/// path, the same `["blk0", …]` ids the scene uses (outermost first).
pub fn places_json(d: &Drawing) -> String {
    let pts = svg::place_points(d);
    let mut s = String::from("[");
    for (i, (p, at)) in d.places.iter().zip(pts).enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"label\":\"{}\",\"x\":{},\"y\":{}",
            json_str(&p.label),
            json_num(at.x),
            json_num(at.y)
        ));
        // the enclosing block path, in the scene's vocabulary (`blk<N>` =
        // index into `Drawing::blocks`, outermost first); only inside `[ ]`,
        // so top-level entries keep their 0.13.0 shape (DECISIONS S15)
        if p.block.is_some() {
            s.push_str(&format!(
                ",\"block\":{}",
                scene::block_path_json(d, p.block)
            ));
        }
        s.push_str(&span_fields(p.span.as_ref()));
        s.push('}');
    }
    s.push(']');
    s
}

/// Build the JSON `passthrough` array: the troff request lines set aside
/// before lexing ([`Drawing::passthrough`]), in source order, each with its
/// text (leading `.` included) and source span. A request continued by
/// column-1 `+` lines is one entry whose `text` contains `\n` and which
/// carries `end_line` (its last line); `end_line` rides only on such
/// continued entries, so single-line entries keep their 0.13.0 shape.
pub fn passthrough_json(d: &Drawing) -> String {
    let mut s = String::from("[");
    for (i, l) in d.passthrough.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{{\"text\":\"{}\"", json_str(&l.text)));
        s.push_str(&span_fields(Some(&l.span)));
        // only a `+`-continued entry spans lines; single-line entries keep
        // the 0.13.0 shape byte for byte
        if l.end_line != l.span.line {
            s.push_str(&format!(",\"end_line\":{}", l.end_line));
        }
        s.push('}');
    }
    s.push(']');
    s
}

/// Build the JSON `raw_args` array of a macro call ([`ir::MacroCall::raw_args`]):
/// one `{"text","line","col","end_col"[,"file"],"end_line"}` object per
/// argument — the argument exactly as written (`text` may contain `\n`)
/// and its range, in the flat span convention of `passthrough`.
pub fn raw_args_json(call: &ir::MacroCall) -> String {
    let mut s = String::from("[");
    for (i, a) in call.raw_args.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{{\"text\":\"{}\"", json_str(&a.text)));
        s.push_str(&span_fields(Some(&a.span)));
        s.push_str(&format!(",\"end_line\":{}}}", a.end_line));
    }
    s.push(']');
    s
}

/// The flat span fields the bundle uses (`objects`, `places`, `passthrough`):
/// `,"line":L,"col":C,"end_col":E[,"file":"…"]`, or nothing when unknown.
fn span_fields(span: Option<&Span>) -> String {
    let Some(span) = span else {
        return String::new();
    };
    let mut s = format!(
        ",\"line\":{},\"col\":{},\"end_col\":{}",
        span.line, span.col, span.end_col
    );
    if let Some(f) = &span.file {
        s.push_str(&format!(",\"file\":\"{}\"", json_str(f)));
    }
    s
}

/// Format a coordinate for JSON: finite, trimmed like the SVG serializer.
fn json_num(x: f64) -> String {
    let v = if x.is_finite() { x } else { 0.0 };
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".into()
    } else {
        s.into()
    }
}

/// Build the JSON diagnostic array emitted by pic `print` statements.
pub fn diagnostics_json(d: &Drawing) -> String {
    let mut s = String::from("[");
    for (i, line) in d.diagnostics.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push('"');
        s.push_str(&json_str(line));
        s.push('"');
    }
    s.push(']');
    s
}

/// Compile options for the `*_with_options` entry points — the library
/// equivalents of the CLI flags. Preludes (`circuits`, `texlabels`) are lexed
/// as their own named source units, NOT glued in front of the user's source,
/// so diagnostic positions always stay relative to the source they belong to
/// (`Diagnostic::file` names an include/library; `None` is the user's input).
#[derive(Debug, Clone, Default)]
pub struct CompileOptions {
    /// Load the embedded circuit-element library (the `-c` flag).
    pub circuits: bool,
    /// Inject `texlabels = 1` as an initializer (the `-t` flag); the source
    /// can still override it.
    pub texlabels: bool,
    /// Resolve `copy "file"` includes relative to this directory.
    pub base: Option<std::path::PathBuf>,
    /// Policy for `copy "file"` filesystem includes — leave the default
    /// (`Unrestricted`, the CLI behavior) for local use; embedders compiling
    /// untrusted source should pick `SandboxedToBase` or `Deny`.
    pub includes: IncludePolicy,
    /// Host ceiling for animation times in seconds. `None` uses the library
    /// default; the source-level `maxanimseconds` variable may lower this, but
    /// cannot raise it.
    pub max_animation_seconds: Option<f64>,
    /// Host ceiling for finite GSAP repeat counts. `None` uses the library
    /// default; `repeat -1` remains the explicit infinite-repeat sentinel. The
    /// source-level `maxanimrepeat` variable may lower this, but cannot raise it.
    pub max_animation_repeat: Option<i64>,
    /// Host ceiling for evaluated `for` loop iterations. `None` uses the
    /// library default. Set this lower for untrusted source.
    pub max_loop_iterations: Option<u64>,
    /// Host ceiling for emitted drawing shapes. `None` uses the library
    /// default. Set this lower for untrusted source.
    pub max_shapes: Option<usize>,
    /// Embedder-supplied named source units (a macro library, a house
    /// style …), spliced after `circuits` and `texlabels`, in order, before
    /// the user's source — each lexed as its own unit, exactly like the
    /// `circuits` library: user lines never shift, positions inside a
    /// prelude carry `file = name`, and objects drawn by a prelude macro
    /// called from user code keep the user's call-site provenance. Names
    /// must be non-empty, unique, free of `"` and line breaks, and not a
    /// reserved name (`circuits`, `<texlabels>`, `features`); a bad name is an
    /// `invalid_options` compile error. [`IncludePolicy`] is unaffected:
    /// the text is given, not read — but a `copy "file"` *inside* a prelude
    /// is an ordinary include and still goes through [`IncludePolicy`] (and
    /// resolves against [`CompileOptions::base`]), so a prelude cannot be
    /// used to escape a sandbox.
    pub preludes: Vec<Prelude>,
    /// Expand the source with m4 before parsing it (Circuit_macros
    /// sources); see [`M4Options`]. The expansion needs the `m4` cargo
    /// feature: without it, `Some` is an `invalid_options` error. After
    /// the expansion, positions in diagnostics are those of the expanded
    /// text ([`m4::expand`] returns it).
    pub m4: Option<M4Options>,
    /// In-memory files for `copy "name"`, as `(name, text)`: a `copy` finds
    /// one here before it looks at the filesystem, and under every
    /// [`IncludePolicy`] — `Deny` included, since the text is given, not
    /// read. This is how an embedder with no filesystem (wasm) supplies a
    /// library that sources `copy`, such as Circuit_macros' `dpictools.pic`.
    /// A `copy` matches the name as written, else the name that equals the
    /// last component of its path (`copy "/any/dir/dpictools.pic"` finds
    /// `dpictools.pic`); the first match wins. Positions inside the file
    /// carry `file` = the name as the `copy` wrote it. The reserved
    /// `copy "circuits"` is not affected.
    pub files: Vec<(String, String)>,
    /// What the source may do beyond drawing: run `sh "…"`, copy
    /// `command "…"` into the SVG. Both off by default — a source from a
    /// stranger then does neither, and says so in `notes`. See [`Trust`].
    pub trust: Trust,
}

/// A named source unit for [`CompileOptions::preludes`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prelude {
    /// The unit's name — what `Diagnostic::file` / span `file` report for
    /// positions inside it.
    pub name: String,
    /// The pic text.
    pub text: String,
}

impl Prelude {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            text: text.into(),
        }
    }
}

impl CompileOptions {
    /// Append a named prelude (builder style).
    pub fn with_prelude(mut self, name: impl Into<String>, text: impl Into<String>) -> Self {
        self.preludes.push(Prelude::new(name, text));
        self
    }

    /// Check the prelude names: the `invalid_options` diagnostic for the
    /// first bad one.
    fn validate(&self) -> Result<(), CompileError> {
        let bad = |msg: String| {
            let info = Diagnostic::new("invalid_options", msg.clone()).hint(
                "prelude names must be non-empty, unique, without `\"` or line breaks, \
                 and not `circuits`, `<texlabels>` or `features`",
            );
            Err(CompileError {
                message: msg,
                info: Box::new(info),
            })
        };
        let mut seen = std::collections::HashSet::new();
        for p in &self.preludes {
            let n = p.name.as_str();
            if n.is_empty() {
                return bad("invalid prelude name: empty".into());
            }
            if n.contains(['"', '\n', '\r']) {
                return bad(format!(
                    "invalid prelude name {n:?}: contains `\"` or a line break"
                ));
            }
            // `features` is what the JS/Python geo bindings stamp on positions
            // inside their injected feature lines (docs/geopic.md)
            if matches!(n, "circuits" | "<texlabels>" | "features") {
                return bad(format!("invalid prelude name {n:?}: reserved"));
            }
            if !seen.insert(n) {
                return bad(format!("invalid prelude name {n:?}: duplicate"));
            }
        }
        Ok(())
    }
}

/// Parse pic source with [`CompileOptions`] (circuits, texlabels, preludes,
/// include policy) into the AST, without evaluating it — the CLI's `--ast`.
pub fn parse_with_options(src: &str, opts: &CompileOptions) -> Result<ast::Picture, CompileError> {
    parse_expanded(src, opts).map(|(picture, _)| picture)
}

/// [`parse_with_options`], plus what m4 reported without failing.
fn parse_expanded(
    src: &str,
    opts: &CompileOptions,
) -> Result<(ast::Picture, Vec<Diagnostic>), CompileError> {
    opts.validate()?;
    let expansion = m4::expand(src, opts)?;
    let (src, warnings) = match &expansion {
        Some(e) => (e.text.as_str(), e.warnings.clone()),
        None => (src, Vec::new()),
    };
    let picture = parse_options(src, opts).map_err(|e| CompileError {
        message: e.to_string(),
        info: Box::new(e.diagnostic()),
    })?;
    Ok((picture, warnings))
}

/// Compile pic source with [`CompileOptions`] into a [`Drawing`].
pub fn compile_with_options(src: &str, opts: &CompileOptions) -> Result<Drawing, String> {
    compile_with_diagnostics(src, opts).map_err(|e| e.message)
}

/// Like [`compile_with_options`], but failures return the structured
/// [`CompileError`] (flat message + [`Diagnostic`]) instead of a bare string —
/// for bindings that attach position data to exceptions/conditions.
pub fn compile_with_diagnostics(src: &str, opts: &CompileOptions) -> Result<Drawing, CompileError> {
    let (picture, m4_warnings) = parse_expanded(src, opts)?;
    let mut drawing = eval::eval_with_limits(&picture, opts.eval_limits()).map_err(|e| {
        // Eval errors carry their own diagnostic when the failure site had
        // one (deferred-parse errors, unknown labels, ordinals — with spans
        // straight from the failing reference's tokens, includes included).
        let info = e
            .info
            .clone()
            .unwrap_or_else(|| Box::new(Diagnostic::new("eval", e.msg.clone())));
        CompileError {
            message: e.msg,
            info,
        }
    })?;
    // what m4 said comes first: it happened first
    drawing.warnings.splice(0..0, m4_warnings);
    Ok(drawing)
}

/// Render pic source to SVG with [`CompileOptions`].
pub fn render_svg_with_options(src: &str, opts: &CompileOptions) -> Result<String, String> {
    Ok(to_svg(&compile_with_options(src, opts)?))
}

fn parse_options(src: &str, opts: &CompileOptions) -> Result<ast::Picture, ParseError> {
    parser::parse_units(
        src,
        ast::IncludeCtx::with_policy(opts.base.clone(), opts.includes)
            .with_files(&opts.files)
            .with_trust(opts.trust),
        opts.circuits,
        opts.texlabels,
        &opts.preludes,
    )
}

impl CompileOptions {
    fn eval_limits(&self) -> EvalLimits {
        EvalLimits {
            max_animation_seconds: self
                .max_animation_seconds
                .unwrap_or(eval::DEFAULT_MAX_ANIMATION_SECONDS),
            max_animation_repeat: self
                .max_animation_repeat
                .unwrap_or(eval::DEFAULT_MAX_ANIMATION_REPEAT),
            max_loop_iterations: self
                .max_loop_iterations
                .unwrap_or(eval::DEFAULT_MAX_LOOP_ITERATIONS),
            max_shapes: self.max_shapes.unwrap_or(eval::DEFAULT_MAX_SHAPES),
        }
    }
}

/// Compile to a single JSON object `{ "svg": "...", "animations": [...],
/// "diagnostics": [...], "warnings": [...], "objects": [...] }` — plus
/// `"places"` / `"passthrough"` when the source defines named places or
/// carries troff lines — or `{ "error": "...",
/// "error_info": { ... } }` on failure. The flat `error` string is kept for
/// backward compatibility with older bindings.
pub fn compile_json(src: &str) -> String {
    compile_json_with_options(src, &CompileOptions::default())
}

/// Compile to a JSON bundle, resolving `copy "file"` includes relative to
/// `base`.
pub fn compile_json_in_dir(src: &str, base: Option<&std::path::Path>) -> String {
    compile_json_with_options(
        src,
        &CompileOptions {
            base: base.map(|p| p.to_path_buf()),
            ..Default::default()
        },
    )
}

/// Compile to a JSON bundle with [`CompileOptions`]. Diagnostic positions are
/// relative to the user's `src` (or carry a `file` naming the include/library
/// they are in) — never to a concatenated stream.
pub fn compile_json_with_options(src: &str, opts: &CompileOptions) -> String {
    match compile_with_diagnostics(src, opts) {
        Ok(d) => drawing_json(&d, None),
        Err(e) => error_json(&e.message, &e.info),
    }
}

/// Compile the scene JSON alone (`rpic --scene`): the scene document on
/// success, or the same `{error, error_info}` object the bundle emits on
/// failure. Scene warnings come back alongside for the caller to surface.
pub fn compile_scene_with_options(
    src: &str,
    opts: &CompileOptions,
    sopts: &SceneOptions,
) -> Result<SceneOutput, CompileError> {
    Ok(scene_json(&compile_with_diagnostics(src, opts)?, sopts))
}

/// Compile to the full JSON bundle **plus** the `scene` key (`rpic
/// --json=all`). Scene warnings are merged into the bundle's `warnings`.
/// The plain [`compile_json_with_options`] stays byte-identical to previous
/// releases — this is the only bundle path that grows.
pub fn compile_json_all_with_options(
    src: &str,
    opts: &CompileOptions,
    sopts: &SceneOptions,
) -> String {
    match compile_with_diagnostics(src, opts) {
        Ok(d) => drawing_json(&d, Some(scene_json(&d, sopts))),
        Err(e) => error_json(&e.message, &e.info),
    }
}

fn drawing_json(d: &Drawing, scene: Option<SceneOutput>) -> String {
    // `animate scroll` adds a top-level hint; omitted when unset so plain
    // bundles stay byte-identical.
    let scroll = if d.anim_scroll {
        ",\"scroll\":true"
    } else {
        ""
    };
    // `draggable` objects ride a top-level `interactions` array; omitted when
    // there are none so plain bundles stay byte-identical.
    let interactions = if d.interactions.is_empty() {
        String::new()
    } else {
        format!(",\"interactions\":{}", interactions_json(d))
    };
    // named places and troff passthrough lines ride only when the source has
    // some, so bundles of sources without them stay byte-identical.
    let places = if d.places.is_empty() {
        String::new()
    } else {
        format!(",\"places\":{}", places_json(d))
    };
    let passthrough = if d.passthrough.is_empty() {
        String::new()
    } else {
        format!(",\"passthrough\":{}", passthrough_json(d))
    };
    let notes = if d.notes.is_empty() {
        String::new()
    } else {
        format!(",\"notes\":{}", diagnostics_json_structured(&d.notes))
    };
    // `--json=all`: the scene rides along and its warnings join the stream.
    // With `scene` = None (the default `--json`) every byte stays as before.
    let (warnings_json, scene_field) = match scene {
        None => (diagnostics_json_structured(&d.warnings), String::new()),
        Some(s) => {
            let all: Vec<Diagnostic> = d
                .warnings
                .iter()
                .chain(s.warnings.iter())
                .cloned()
                .collect();
            (
                diagnostics_json_structured(&all),
                format!(",\"scene\":{}", s.json),
            )
        }
    };
    format!(
        "{{\"svg\":\"{}\",\"animations\":{},\"diagnostics\":{},\"warnings\":{},\"objects\":{}{}{}{}{}{}{}}}",
        json_str(&to_svg(d)),
        animations_json(d),
        diagnostics_json(d),
        warnings_json,
        objects_json(d),
        places,
        passthrough,
        notes,
        interactions,
        scroll,
        scene_field
    )
}

/// Build the JSON `interactions` array (`[{id,kind:"drag",inertia?,bounds?,
/// axis?},…]`) for the `draggable` directives — the GSAP Draggable targets.
pub fn interactions_json(d: &Drawing) -> String {
    let mut s = String::from("[");
    for (i, x) in d.interactions.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{{\"id\":\"s{}\",\"kind\":\"drag\"", x.shape));
        if x.inertia {
            s.push_str(",\"inertia\":true");
        }
        if let Some(b) = x.bounds {
            s.push_str(&format!(",\"bounds\":\"s{b}\""));
        }
        if let Some(axis) = x.axis {
            s.push_str(&format!(",\"axis\":\"{axis}\""));
        }
        s.push('}');
    }
    s.push(']');
    s
}

fn error_json(message: &str, diagnostic: &Diagnostic) -> String {
    format!(
        "{{\"error\":\"{}\",\"error_info\":{},\"warnings\":[]}}",
        json_str(message),
        diagnostic_json(diagnostic)
    )
}

fn diagnostics_json_structured(items: &[Diagnostic]) -> String {
    let mut s = String::from("[");
    for (i, d) in items.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&diagnostic_json(d));
    }
    s.push(']');
    s
}

/// One [`Diagnostic`] as the JSON object the bundle's `warnings` and
/// `error_info` carry (`message`, `line`, `col`, `end_col`, `file`, `kind`,
/// `found`, `expected`, `hint`) — for bindings that assemble their own
/// result objects around engine diagnostics.
pub fn diagnostic_json(d: &Diagnostic) -> String {
    let mut s = String::from("{");
    s.push_str(&format!("\"message\":\"{}\"", json_str(&d.message)));
    s.push_str(&format!(",\"line\":{}", json_opt_u32(d.line)));
    s.push_str(&format!(",\"col\":{}", json_opt_u32(d.col)));
    s.push_str(&format!(",\"end_col\":{}", json_opt_u32(d.end_col)));
    s.push_str(&format!(",\"file\":{}", json_opt_str(d.file.as_deref())));
    s.push_str(&format!(",\"kind\":\"{}\"", json_str(&d.kind)));
    s.push_str(&format!(",\"found\":{}", json_opt_str(d.found.as_deref())));
    s.push_str(&format!(
        ",\"expected\":{}",
        json_opt_str(d.expected.as_deref())
    ));
    s.push_str(&format!(",\"hint\":{}", json_opt_str(d.hint.as_deref())));
    s.push('}');
    s
}

fn json_opt_u32(v: Option<u32>) -> String {
    v.map(|n| n.to_string()).unwrap_or_else(|| "null".into())
}

fn json_opt_str(v: Option<&str>) -> String {
    v.map(|s| format!("\"{}\"", json_str(s)))
        .unwrap_or_else(|| "null".into())
}

/// Escape a string for embedding inside a JSON string literal.
pub(crate) fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_bundles_svg_and_animations() {
        let j = compile_json("box\nanimate last box with \"fade\"");
        assert!(j.starts_with("{\"svg\":\"<svg"));
        assert!(j.contains("<g id=\\\"s0\\\">")); // stable id, JSON-escaped
        assert!(j.contains("\"animations\":[{\"id\":\"s0\",\"effect\":\"fade\""));
        assert!(j.contains("\"diagnostics\":[]"));
        // A plain animation carries none of the optional GSAP keys, so the
        // object closes right after duration (byte-inert when unused).
        assert!(j.contains("\"effect\":\"fade\",\"start\":0,\"duration\":0.6}"));
    }

    #[test]
    fn json_emits_places_and_passthrough_only_when_present() {
        // byte-inert for sources without them
        let plain = compile_json("box");
        assert!(!plain.contains("\"places\""), "{plain}");
        assert!(!plain.contains("\"passthrough\""), "{plain}");

        let j = compile_json("box wid 1 ht 0.5\nP: last box.e\n.ft B\n");
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        // the place rides in SVG user units, the `objects` bbox frame: P is
        // the box's east edge, i.e. bbox right edge, vertically centred
        let bb = &v["objects"][0]["bbox"];
        let p = &v["places"][0];
        assert_eq!(p["label"], "P");
        let x = p["x"].as_f64().unwrap();
        let y = p["y"].as_f64().unwrap();
        let (bx, by) = (bb["x"].as_f64().unwrap(), bb["y"].as_f64().unwrap());
        assert!((x - (bx + 96.0)).abs() < 1e-3, "{j}");
        assert!((y - (by + 24.0)).abs() < 1e-3, "{j}");
        // flat span fields, like `objects`
        assert_eq!(
            (p["line"].as_u64(), p["col"].as_u64(), p["end_col"].as_u64()),
            (Some(2), Some(1), Some(2))
        );
        assert!(p.get("file").is_none());
        // troff lines: text + span
        let t = &v["passthrough"][0];
        assert_eq!(t["text"], ".ft B");
        assert_eq!(
            (t["line"].as_u64(), t["col"].as_u64(), t["end_col"].as_u64()),
            (Some(3), Some(1), Some(6))
        );
        assert_eq!(v["passthrough"].as_array().unwrap().len(), 1);
        // key order: right after `objects`, before the optional GSAP keys
        assert!(j.contains("}],\"places\":[{"), "{j}");
        assert!(
            j.contains("\"passthrough\":[{\"text\":\".ft B\",\"line\":3,\"col\":1,\"end_col\":6}]"),
            "{j}"
        );
    }

    #[test]
    fn json_places_carry_block_path_only_inside_blocks() {
        // #453: the issue's repro — C names its block, A and D keep the
        // 0.13.0 shape byte for byte
        let j = compile_json("A: (0,0)\nB: [ C: (1,1); box at C ]\nD: (2,0)\n");
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        let p = v["places"].as_array().unwrap();
        assert_eq!(p[1]["label"], "C");
        assert_eq!(p[1]["block"], serde_json::json!(["blk0"]));
        assert!(p[0].get("block").is_none() && p[2].get("block").is_none());
        // key order: after the point, before the span
        assert!(
            j.contains(
                "\"label\":\"C\",\"x\":37.0667,\"y\":24.5333,\"block\":[\"blk0\"],\"line\":2"
            ),
            "{j}"
        );
        assert!(
            j.contains("{\"label\":\"A\",\"x\":1.0667,\"y\":24.5333,\"line\":1,"),
            "{j}"
        );
    }

    #[test]
    fn json_passthrough_entry_spans_its_continuation_lines() {
        // #425: `+` continuation lines join their request; only such an
        // entry gains `end_line` (single-line entries keep their shape)
        let j = compile_json(".ft B\n+ more\nbox\n.sp\n");
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        assert!(v.get("error").is_none(), "{j}");
        let t = &v["passthrough"];
        assert_eq!(t[0]["text"], ".ft B\n+ more");
        assert_eq!(
            (
                t[0]["line"].as_u64(),
                t[0]["end_line"].as_u64(),
                t[0]["end_col"].as_u64()
            ),
            (Some(1), Some(2), Some(7))
        );
        assert!(
            j.contains("{\"text\":\".sp\",\"line\":4,\"col\":1,\"end_col\":4}"),
            "{j}"
        );
    }

    #[test]
    fn scene_block_call_carries_raw_args() {
        let d = compile("define r { [ box ] }\nr(1e-9 , \"a, b\")").unwrap();
        let out = scene_json(&d, &SceneOptions::default());
        let v: serde_json::Value = serde_json::from_str(&out.json).unwrap();
        let blk = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "block")
            .unwrap();
        let call = &blk["call"];
        assert_eq!(call["args"][0], "0.000000001");
        assert_eq!(call["raw_args"][0]["text"], "1e-9");
        assert_eq!(call["raw_args"][1]["text"], "\"a, b\"");
        assert_eq!(
            (
                call["raw_args"][1]["line"].as_u64(),
                call["raw_args"][1]["col"].as_u64(),
                call["raw_args"][1]["end_line"].as_u64(),
                call["raw_args"][1]["end_col"].as_u64()
            ),
            (Some(2), Some(10), Some(2), Some(16))
        );
        assert!(call["raw_args"][0].get("file").is_none());
    }

    #[test]
    fn json_emits_repeat_yoyo_ease_only_when_set() {
        let j = compile_json(
            "box\nanimate last box with \"pop\" for 0.4 repeat -1 yoyo ease \"power2.inOut\"",
        );
        assert!(
            j.contains(
                "\"effect\":\"pop\",\"start\":0,\"duration\":0.4,\"repeat\":-1,\"yoyo\":true,\"ease\":\"power2.inOut\"}"
            ),
            "{j}"
        );
    }

    #[test]
    fn json_emits_draw_range_only_when_set() {
        // A plain draw carries no range keys (byte-inert).
        let j = compile_json("line right 2\nanimate last with \"draw\" for 1");
        assert!(
            j.contains("\"effect\":\"draw\",\"start\":0,\"duration\":1}"),
            "{j}"
        );
        // A window rides `drawFrom`/`drawTo` as fractions.
        let j = compile_json("line right 2\nanimate last with \"draw\" from 40% to 60% for 1");
        assert!(
            j.contains(
                "\"effect\":\"draw\",\"start\":0,\"duration\":1,\"drawFrom\":0.4,\"drawTo\":0.6}"
            ),
            "{j}"
        );
        // `to`-only leaves the start at the beginning.
        let j = compile_json("line right 2\nanimate last with \"draw\" to 60% for 1");
        assert!(j.contains("\"duration\":1,\"drawTo\":0.6}"), "{j}");
    }

    #[test]
    fn json_emits_move_path_reference() {
        let j = compile_json("L: line right 3\nD: dot at L.start\nanimate D with \"move\" along L");
        // The dot (s1) moves along the line (s0); the path id rides the entry.
        assert!(
            j.contains(
                "\"id\":\"s1\",\"effect\":\"move\",\"start\":0,\"duration\":0.6,\"path\":\"s0\"}"
            ),
            "{j}"
        );
    }

    #[test]
    fn json_emits_highlight_colour() {
        let j = compile_json("box\nanimate last box with \"highlight\" to rgb(255,140,0)");
        assert!(
            j.contains(
                "\"effect\":\"highlight\",\"start\":0,\"duration\":0.6,\"color\":\"#ff8c00\"}"
            ),
            "{j}"
        );
    }

    #[test]
    fn json_emits_morph_target_reference() {
        let j = compile_json("A: box\nB: circle at A+(2,0)\nanimate A with \"morph\" into B for 1");
        assert!(
            j.contains(
                "\"id\":\"s0\",\"effect\":\"morph\",\"start\":0,\"duration\":1,\"morph\":\"s1\"}"
            ),
            "{j}"
        );
    }

    #[test]
    fn json_objects_carry_link_only_when_set() {
        let j = compile_json("box link \"https://rpic.dev\"\ncircle");
        assert!(
            j.contains("\"id\":\"s0\",\"kind\":\"box\",\"bbox\"")
                && j.contains("\"link\":\"https://rpic.dev\""),
            "{j}"
        );
        // the SVG side carries the anchor wrapper, JSON-escaped
        assert!(
            j.contains("<a href=\\\"https://rpic.dev\\\" class=\\\"rpic-link\\\">"),
            "{j}"
        );
        // the unlinked circle has no link key
        let circle_entry = &j[j.find("\"id\":\"s1\"").unwrap()..];
        assert!(
            !circle_entry[..circle_entry.find('}').unwrap()].contains("link"),
            "{j}"
        );
        // plain bundles stay byte-inert: no link key, no anchor
        let plain = compile_json("box\ncircle");
        assert!(!plain.contains("link"), "{plain}");
        assert!(!plain.contains("<a "), "{plain}");
    }

    #[test]
    fn json_emits_scroll_hint_only_when_set() {
        let on = compile_json("box\nanimate last box with \"fade\"\nanimate scroll");
        assert!(on.contains(",\"scroll\":true}"), "{on}");
        let off = compile_json("box\nanimate last box with \"fade\"");
        assert!(!off.contains("scroll"), "{off}");
    }

    #[test]
    fn json_emits_out_and_slide_direction() {
        let j = compile_json("box\nanimate last box with \"slide\" from left for 0.4 out");
        assert!(
            j.contains(
                "\"effect\":\"slide\",\"start\":0,\"duration\":0.4,\"out\":true,\"from\":\"left\"}"
            ),
            "{j}"
        );
    }

    #[test]
    fn json_stagger_expands_to_plain_entries() {
        // stagger fans into one ordinary entry per child — no new key, so the
        // manifest schema is unchanged.
        let j = compile_json("B: [ box; box ]\nanimate B with \"fade\" for 0.2 stagger 0.1");
        assert!(
            j.contains(
                "[{\"id\":\"s0\",\"effect\":\"fade\",\"start\":0,\"duration\":0.2},{\"id\":\"s1\",\"effect\":\"fade\",\"start\":0.1,\"duration\":0.2}]"
            ),
            "{j}"
        );
    }

    #[test]
    fn json_exports_object_geometry() {
        // #227: one entry per <g id="sN">, bbox in the viewBox's units,
        // span of the producing statement.
        let j = compile_json("box wid 1 ht 0.5\narrow right 0.5");
        assert!(
            j.contains("\"objects\":[{\"id\":\"s0\",\"kind\":\"box\",\"bbox\":{"),
            "{j}"
        );
        // 1in × 0.5in box = 96 × 48 SVG px
        assert!(j.contains("\"w\":96,\"h\":48"), "{j}");
        assert!(j.contains("\"kind\":\"path\""), "{j}");
        assert!(j.contains("\"line\":2,\"col\":1"), "{j}");
    }

    #[test]
    fn json_object_geometry_marks_invisible_shapes() {
        let j = compile_json("box invis \"x\"");
        // the invisible box still draws its text: box shape null, text real
        assert!(j.contains("\"kind\":\"box\",\"bbox\":null"), "{j}");
    }

    #[test]
    fn json_object_geometry_names_library_sources() {
        // objects drawn by the circuits library carry file:"circuits";
        // the user's own statements stay file-less.
        let opts = CompileOptions {
            circuits: true,
            ..Default::default()
        };
        let j = compile_json_with_options("A:(0,0); B:(2,0)\nresistor(A,B)", &opts);
        assert!(j.contains("\"file\":\"circuits\""), "{j}");
    }

    #[test]
    fn json_object_geometry_matches_svg_rect() {
        // the exported bbox must agree with the emitted <rect> attributes
        let d = compile("box wid 1 ht 0.5").unwrap();
        let svg = to_svg(&d);
        let g = svg::object_geometries(&d);
        let (x, y, w, h) = g[0].bbox.unwrap();
        let rect = svg.lines().find(|l| l.contains("<rect")).unwrap();
        for (attr, v) in [("x", x), ("y", y), ("width", w), ("height", h)] {
            let needle = format!("{attr}=\"");
            let i = rect.find(&needle).unwrap() + needle.len();
            let s = &rect[i..rect[i..].find('"').unwrap() + i];
            let got: f64 = s.parse().unwrap();
            assert!((got - v).abs() < 1e-3, "{attr}: rect {got} vs bbox {v}");
        }
    }

    #[test]
    fn json_reports_errors() {
        let j = compile_json("copy \"oops\"");
        assert!(j.contains("\"error\""));
        assert!(j.contains("\"error_info\""));
    }

    #[test]
    fn json_reports_print_diagnostics() {
        let j = compile_json("print \"hi\"\nprint 2+3");
        assert!(j.contains("\"diagnostics\":[\"hi\",\"5\"]"));
    }

    #[test]
    fn circuit_elements_take_labels() {
        // #425 item 3: the library's two-terminal elements are flat macros
        // (assignments, then the strokes); `X1: resistor(A,B)` names their
        // group without moving a stroke
        let opts = CompileOptions {
            circuits: true,
            ..Default::default()
        };
        let body = "A: (0,0); B: (2,0)\nresistor(A,B)\ncapacitor(B,(3,0))";
        let labelled = "A: (0,0); B: (2,0)\nR1: resistor(A,B)\nC1: capacitor(B,(3,0))\n\
                        N: R1.n; W: R1.w; E: C1.e";
        let plain = compile_with_options(body, &opts).unwrap();
        let d = compile_with_options(labelled, &opts).unwrap();
        assert_eq!(plain.shapes, d.shapes);
        let at = |n: &str| d.places.iter().find(|p| p.label == n).unwrap().at;
        assert!((at("W").x - 0.0).abs() < 1e-9 && (at("E").x - 3.0).abs() < 1e-9);
        assert!((at("N").x - 1.0).abs() < 1e-9 && at("N").y > 0.0);
        let r1 = d
            .blocks
            .iter()
            .find(|b| b.label.as_deref() == Some("R1"))
            .unwrap();
        let call = r1.call.as_ref().unwrap();
        assert_eq!(
            (call.name.as_str(), call.args.as_slice()),
            ("resistor", &["A".to_string(), "B".to_string()][..])
        );
        assert_eq!(r1.span.as_ref().unwrap().file, None);
    }

    #[test]
    fn a_shadowing_prelude_reuses_the_library_geometry() {
        // #425 item 3: an embedder that redefines `switch` (to add pins)
        // draws the library's strokes through `__switch` instead of a copy,
        // and the labelled call exposes the pins it added
        let opts = CompileOptions {
            circuits: true,
            ..Default::default()
        };
        let std = compile_with_options("A: (0,0); B: (2,0)\nswitch(A,B)", &opts).unwrap();
        let src = "define switch { __switch($1,$2); P: circle invis rad 0 at $1 }\n\
                   A: (0,0); B: (2,0)\nS1: switch(A,B)\nQ: S1.P; E: S1.e";
        let d = compile_with_options(src, &opts).unwrap();
        assert_eq!(d.shapes[..std.shapes.len()], std.shapes[..]);
        let at = |n: &str| d.places.iter().find(|p| p.label == n).unwrap().at;
        assert!(at("Q").x.abs() < 1e-9 && (at("E").x - 2.0).abs() < 1e-9);
    }

    #[test]
    fn copy_circuits_loads_the_embedded_library() {
        // `copy "circuits"` is the in-source spelling of `-c`: byte-identical
        // output, and it works with no base dir (the wasm/compile_json case,
        // where file includes are unavailable).
        let body = "A:(0,0); B:(2,0)\nresistor(A,B)";
        let via_copy = compile(&format!("copy \"circuits\"\n{body}")).unwrap();
        let via_flag = compile(&format!("{CIRCUITS}\n{body}")).unwrap();
        assert_eq!(to_svg(&via_copy), to_svg(&via_flag));
    }

    #[test]
    fn copy_circuits_is_idempotent_with_the_flag() {
        // `-c` plus an explicit `copy "circuits"` must not double-load (the
        // second load is skipped) — same bytes as the flag alone.
        let body = "A:(0,0); B:(2,0)\nresistor(A,B)";
        let both = compile(&format!("{CIRCUITS}\ncopy \"circuits\"\n{body}")).unwrap();
        let flag = compile(&format!("{CIRCUITS}\n{body}")).unwrap();
        assert_eq!(to_svg(&both), to_svg(&flag));
    }

    #[test]
    fn options_preludes_do_not_shift_user_positions() {
        // #181 acceptance: with the circuits/texlabels preludes on, an error
        // on the user's line 1 reports line 1 (not ~1093), file null.
        let opts = CompileOptions {
            circuits: true,
            texlabels: true,
            ..Default::default()
        };
        let j = compile_json_with_options("bxo\n", &opts);
        assert!(j.contains("\"line\":1"), "{j}");
        assert!(j.contains("\"col\":1"), "{j}");
        assert!(j.contains("\"file\":null"), "{j}");
        assert!(j.contains("\"error\":\"1:1: expected an object"), "{j}");
    }

    #[test]
    fn options_output_matches_the_prepending_it_replaces() {
        // The prelude splice must be behaviorally identical to the old
        // string-prepending: byte-identical SVG.
        let body = "A:(0,0); B:(2,0)\nresistor(A,B)";
        let opts = CompileOptions {
            circuits: true,
            ..Default::default()
        };
        let via_opts = compile_with_options(body, &opts).unwrap();
        let via_prepend = compile(&format!("{CIRCUITS}\n{body}")).unwrap();
        assert_eq!(to_svg(&via_opts), to_svg(&via_prepend));
    }

    // ---- #450: embedder preludes as named units ----------------------------

    const VSRC: &str = "define vsrc { [ line from $1 to $2; circle rad 0.1 at last line.c ] }\nPmark: (5,5)\n.ft B\n";

    fn with_vsrc() -> CompileOptions {
        CompileOptions::default().with_prelude("dune prelude", VSRC)
    }

    #[test]
    fn substituted_strings_keep_the_prelude_provenance() {
        // `"$1"` inside a prelude macro body is rebuilt by substitute(); the
        // new token must keep the body's file and width, not become a user
        // position at the prelude's own line (found by the Studio on 0.17.0)
        let opts = CompileOptions::default()
            .with_prelude("dune prelude", "define lbl { \"$1\" at (0,0) }\n");
        let d = compile_with_options("lbl(hi)\n", &opts).unwrap();
        let span = d.shape_spans[0].as_ref().expect("text has a span");
        assert_eq!(span.file.as_deref(), Some("dune prelude"));
        assert_eq!((span.line, span.col), (1, 14));
        assert!(
            span.end_col >= span.col + 4,
            "end_col {} covers the literal",
            span.end_col
        );
        // through a USER wrapper macro the label is still the prelude's (the
        // Studio could not tell this case apart: the outermost call is the
        // user's own macro)
        let d = compile_with_options("define myV { lbl($1) }\nmyV(hi)\n", &opts).unwrap();
        let span = d.shape_spans[0].as_ref().unwrap();
        assert_eq!((span.line, span.file.as_deref()), (1, Some("dune prelude")));
        // and a user-level `$`-string keeps being the user's, as before
        let d = compile("define u { \"$1\" at (0,0) }\nu(hi)\n").unwrap();
        let span = d.shape_spans[0].as_ref().unwrap();
        assert_eq!((span.line, span.file.as_deref()), (1, None));
    }

    #[test]
    fn prelude_macro_keeps_the_user_call_site() {
        let src = "A: (0,0); B: (1,0)\n\nV1: vsrc(A,B)\n";
        let d = compile_with_options(src, &with_vsrc()).unwrap();
        // the block is the user's line 3, no file; its call records the
        // arguments where the user wrote them
        let b = &d.blocks[0];
        assert_eq!(b.label.as_deref(), Some("V1"));
        let span = b.span.as_ref().unwrap();
        assert_eq!((span.line, span.col, span.file.as_deref()), (3, 5, None));
        let call = b.call.as_ref().unwrap();
        assert_eq!(call.name, "vsrc");
        let raw: Vec<_> = call
            .raw_args
            .iter()
            .map(|a| {
                (
                    a.text.as_str(),
                    a.span.line,
                    a.span.col,
                    a.span.file.clone(),
                )
            })
            .collect();
        assert_eq!(raw, [("A", 3, 10, None), ("B", 3, 12, None)]);
        // the shapes drawn by the body point into the prelude, by name
        assert!(
            d.shape_spans
                .iter()
                .flatten()
                .all(|s| s.file.as_deref() == Some("dune prelude"))
        );
        // places and passthrough inside the prelude name it too; user
        // places stay file-less
        let pm = d.places.iter().find(|p| p.label == "Pmark").unwrap();
        let ps = pm.span.as_ref().unwrap();
        assert_eq!((ps.line, ps.file.as_deref()), (2, Some("dune prelude")));
        let pa = d.places.iter().find(|p| p.label == "A").unwrap();
        assert_eq!(pa.span.as_ref().unwrap().file, None);
        assert_eq!(d.passthrough.len(), 1);
        assert_eq!(d.passthrough[0].text, ".ft B");
        assert_eq!(
            (
                d.passthrough[0].span.line,
                d.passthrough[0].span.file.as_deref()
            ),
            (3, Some("dune prelude"))
        );
        // the JSON bundle says the same
        let j = compile_json_with_options(src, &with_vsrc());
        assert!(j.contains("\"file\":\"dune prelude\""), "{j}");
    }

    #[test]
    fn prelude_does_not_shift_user_errors() {
        let src = "box\nbxo\n";
        let plain = compile_with_diagnostics(src, &CompileOptions::default()).unwrap_err();
        let pre = compile_with_diagnostics(src, &with_vsrc()).unwrap_err();
        assert_eq!(plain.message, pre.message);
        assert_eq!(plain.info, pre.info);
        assert_eq!((pre.info.line, pre.info.file.as_deref()), (Some(2), None));
    }

    #[test]
    fn prelude_internal_errors_name_the_prelude() {
        let opts = CompileOptions::default().with_prelude("house", "box\n\nbxo\n");
        let e = compile_with_diagnostics("circle\n", &opts).unwrap_err();
        assert_eq!(
            (e.info.line, e.info.file.as_deref()),
            (Some(3), Some("house"))
        );
        // an error in a prelude macro *body*, expanded from user code, also
        // points into the prelude
        let opts = CompileOptions::default().with_prelude("lib", "define m { box wid ) ht $1 }\n");
        let e = compile_with_diagnostics("box\nm(1)\n", &opts).unwrap_err();
        assert_eq!(e.info.file.as_deref(), Some("lib"), "{e:?}");
    }

    #[test]
    fn preludes_splice_in_order_after_circuits() {
        // the second prelude sees the first's definitions and the library
        let opts = CompileOptions {
            circuits: true,
            ..Default::default()
        }
        .with_prelude("one", "define w { 2 }\n")
        .with_prelude("two", "define r2 { resistor($1,$2) }\nwid2 = w\n");
        let d = compile_with_options("A:(0,0); B:(wid2,0)\nr2(A,B)\n", &opts).unwrap();
        assert!(!d.shapes.is_empty());
        // the user's source is still sovereign: it can redefine a prelude macro
        let opts = CompileOptions::default().with_prelude("one", "define w { 2 }\n");
        let d = compile_with_options("define w { 3 }\nbox wid w\n", &opts).unwrap();
        let plain = compile("box wid 3\n").unwrap();
        assert_eq!(to_svg(&d), to_svg(&plain));
        // and an empty preludes list is the plain compile, byte for byte
        let src = "box \"x\"; arrow; circle\n";
        assert_eq!(
            compile_json_with_options(src, &CompileOptions::default()),
            compile_json(src)
        );
    }

    #[test]
    fn prelude_names_are_validated() {
        for (names, why) in [
            (vec![""], "empty"),
            (vec!["a\"b"], "contains"),
            (vec!["a\nb"], "contains"),
            (vec!["circuits"], "reserved"),
            (vec!["<texlabels>"], "reserved"),
            (vec!["features"], "reserved"),
            (vec!["x", "x"], "duplicate"),
        ] {
            let mut opts = CompileOptions::default();
            for n in names {
                opts = opts.with_prelude(n, "box\n");
            }
            let e = compile_with_diagnostics("box\n", &opts).unwrap_err();
            assert_eq!(e.info.kind, "invalid_options", "{e:?}");
            assert!(e.message.contains(why), "{}", e.message);
            let j = compile_json_with_options("box\n", &opts);
            assert!(j.contains("\"kind\":\"invalid_options\""), "{j}");
        }
    }

    #[test]
    fn a_copy_inside_a_prelude_obeys_the_include_policy() {
        let opts = CompileOptions {
            includes: IncludePolicy::Deny,
            ..Default::default()
        }
        .with_prelude("lib", "box\ncopy \"secret.pic\"\n");
        let e = compile_with_diagnostics("circle\n", &opts).unwrap_err();
        assert_eq!(e.info.kind, "include_denied", "{e:?}");
        assert_eq!(
            (e.info.line, e.info.file.as_deref()),
            (Some(2), Some("lib"))
        );
    }

    #[test]
    fn prelude_scene_spans_carry_the_file() {
        let src = "A: (0,0); B: (1,0)\nV1: vsrc(A,B)\n";
        let out = compile_scene_with_options(src, &with_vsrc(), &SceneOptions::default()).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out.json).unwrap();
        let items = v["items"].as_array().unwrap();
        let blk = items.iter().find(|i| i["kind"] == "block").unwrap();
        assert_eq!(blk["span"]["line"], 2);
        assert!(blk["span"].get("file").is_none(), "{blk}");
        assert!(
            items
                .iter()
                .filter(|i| i["kind"] != "block")
                .all(|i| i["span"]["file"] == "dune prelude"),
            "{items:?}"
        );
    }

    #[test]
    fn options_texlabels_is_an_initializer_only() {
        // the source stays sovereign: `texlabels = 0` overrides the prelude
        let opts = CompileOptions {
            texlabels: true,
            ..Default::default()
        };
        let j = compile_json_with_options("texlabels = 0\nbox \"$x$\"\n", &opts);
        assert!(!j.contains("no math renderer"), "{j}");
    }

    #[test]
    fn options_cap_animation_limits() {
        let repeat_opts = CompileOptions {
            max_animation_repeat: Some(2),
            ..Default::default()
        };
        let err =
            compile_with_options("box\nanimate last box with \"fade\" repeat 3", &repeat_opts)
                .unwrap_err();
        assert!(err.contains("animation repeat must be at most 2"), "{err}");

        let err = compile_with_options(
            "maxanimrepeat = 3\nbox\nanimate last box with \"fade\" repeat 2",
            &repeat_opts,
        )
        .unwrap_err();
        assert!(err.contains("maxanimrepeat must be at most 2"), "{err}");

        assert!(
            compile_with_options(
                "maxanimrepeat = 1\nbox\nanimate last box with \"fade\" repeat 1",
                &repeat_opts,
            )
            .is_ok()
        );

        let seconds_opts = CompileOptions {
            max_animation_seconds: Some(0.5),
            ..Default::default()
        };
        let err =
            compile_with_options("box\nanimate last box with \"fade\"", &seconds_opts).unwrap_err();
        assert!(
            err.contains("animation duration must be at most 0.5"),
            "{err}"
        );
        assert!(
            compile_with_options(
                "maxanimseconds = 0.2\nbox\nanimate last box with \"fade\" for 0.2",
                &seconds_opts,
            )
            .is_ok()
        );
    }

    #[test]
    fn options_cap_eval_budgets() {
        let loop_opts = CompileOptions {
            max_loop_iterations: Some(2),
            ..Default::default()
        };
        let err = compile_with_options("for i = 1 to 3 do { bxo }", &loop_opts).unwrap_err();
        assert!(err.contains("for loop exceeded 2 iterations"), "{err}");

        let shape_opts = CompileOptions {
            max_shapes: Some(1),
            ..Default::default()
        };
        let err = compile_with_options("box\nbox", &shape_opts).unwrap_err();
        assert!(err.contains("drawing exceeded 1 shapes"), "{err}");
    }

    #[test]
    fn options_reject_invalid_animation_limits() {
        let repeat_opts = CompileOptions {
            max_animation_repeat: Some(-1),
            ..Default::default()
        };
        let err = compile_with_options("box", &repeat_opts).unwrap_err();
        assert!(err.contains("max_animation_repeat option must be non-negative"));

        let seconds_opts = CompileOptions {
            max_animation_seconds: Some(f64::INFINITY),
            ..Default::default()
        };
        let err = compile_with_options("box", &seconds_opts).unwrap_err();
        assert!(err.contains("max_animation_seconds option must be finite"));
    }

    #[test]
    fn diagnostics_inside_an_include_name_the_file() {
        // #181 acceptance: a warning (or error) inside a `copy`'d file carries
        // the include's name and include-relative position.
        let dir = std::env::temp_dir().join(format!("rpic_incl_diag_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("warn.pic"), "# comment\nbox \"a\" dashd\n").unwrap();
        let j = compile_json_in_dir("circle\ncopy \"warn.pic\"", Some(dir.as_path()));
        assert!(j.contains("\"kind\":\"ignored_attribute\""), "{j}");
        assert!(j.contains("\"file\":\"warn.pic\""), "{j}");
        assert!(j.contains("\"line\":2"), "{j}"); // include-relative, not stream

        std::fs::write(dir.join("bad.pic"), "bxo\n").unwrap();
        let e = compile_json_in_dir("circle\ncopy \"bad.pic\"", Some(dir.as_path()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            e.contains("\"error\":\"bad.pic:1:1: expected an object"),
            "{e}"
        );
        assert!(e.contains("\"file\":\"bad.pic\""), "{e}");
        assert!(e.contains("\"line\":1"), "{e}");
    }

    #[test]
    fn include_policy_sandboxes_and_denies() {
        // layout: root/outside.pic (outside the fence), root/base/inc.pic (in)
        let root = std::env::temp_dir().join(format!("rpic_inc_policy_{}", std::process::id()));
        let base = root.join("base");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(root.join("outside.pic"), "circle\n").unwrap();
        std::fs::write(base.join("inc.pic"), "box wid 0.5 ht 0.5\n").unwrap();

        let sandboxed = CompileOptions {
            base: Some(base.clone()),
            includes: IncludePolicy::SandboxedToBase,
            ..Default::default()
        };
        // in-base include works
        assert!(compile_with_options("copy \"inc.pic\"\nbox", &sandboxed).is_ok());
        // `..` escape is denied, with the structured kind and the copy's span
        let esc = compile_json_with_options("copy \"../outside.pic\"\nbox", &sandboxed);
        assert!(esc.contains("\"kind\":\"include_denied\""), "{esc}");
        assert!(esc.contains("outside the include base directory"), "{esc}");
        assert!(esc.contains("\"line\":1"), "{esc}");
        // absolute paths are denied outright
        let abs_src = format!("copy \"{}\"\nbox", root.join("outside.pic").display());
        let abs = compile_json_with_options(&abs_src, &sandboxed);
        assert!(abs.contains("\"kind\":\"include_denied\""), "{abs}");
        assert!(abs.contains("absolute paths are not allowed"), "{abs}");
        // symlink pointing out of the fence is caught by canonicalization
        #[cfg(unix)]
        {
            let link = base.join("link.pic");
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(root.join("outside.pic"), &link).unwrap();
            let sym = compile_json_with_options("copy \"link.pic\"\nbox", &sandboxed);
            assert!(sym.contains("\"kind\":\"include_denied\""), "{sym}");
        }
        // the embedded library is not a filesystem include — always available
        assert!(
            compile_with_options(
                "copy \"circuits\"\nA:(0,0); B:(1,0)\nresistor(A,B)",
                &sandboxed
            )
            .is_ok()
        );

        let deny = CompileOptions {
            base: Some(base.clone()),
            includes: IncludePolicy::Deny,
            ..Default::default()
        };
        let d = compile_json_with_options("copy \"inc.pic\"\nbox", &deny);
        assert!(d.contains("\"kind\":\"include_denied\""), "{d}");
        assert!(d.contains("disabled by the include policy"), "{d}");
        assert!(compile_with_options("copy \"circuits\"\nbox", &deny).is_ok());

        // default stays the CLI behavior: `..` resolution is allowed
        let open = CompileOptions {
            base: Some(base.clone()),
            ..Default::default()
        };
        assert!(compile_with_options("copy \"../outside.pic\"\nbox", &open).is_ok());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_finds_in_memory_files_under_every_policy() {
        let lib = "define twin { box \"$1\"; box \"$1\" }\n";
        for includes in [
            IncludePolicy::Deny,
            IncludePolicy::SandboxedToBase,
            IncludePolicy::Unrestricted,
        ] {
            let opts = CompileOptions {
                includes,
                files: vec![("lib.pic".into(), lib.into())],
                ..Default::default()
            };
            // by the name as written, and by the last component of a path
            for copy in ["lib.pic", "/no/such/dir/lib.pic", "..\\x\\lib.pic"] {
                let d = compile_with_options(&format!("copy \"{copy}\"\ntwin(a)"), &opts)
                    .unwrap_or_else(|e| panic!("{includes:?} {copy}: {e}"));
                assert_eq!(d.shapes.len(), 2, "{includes:?} {copy}");
            }
            // anything else is still the policy's business
            if includes == IncludePolicy::Deny {
                let j = compile_json_with_options("copy \"other.pic\"\nbox", &opts);
                assert!(j.contains("\"kind\":\"include_denied\""), "{j}");
            }
        }
    }

    #[test]
    fn in_memory_files_copy_each_other_and_report_their_own_positions() {
        let opts = CompileOptions {
            includes: IncludePolicy::Deny,
            files: vec![
                ("a.pic".into(), "copy \"b.pic\"\nbox\n".into()),
                ("b.pic".into(), "circle\n".into()),
                ("bad.pic".into(), "box\nbxo\n".into()),
                ("loop.pic".into(), "copy \"loop.pic\"\n".into()),
                // an exact name wins over a last-component match
                ("x/lib.pic".into(), "box; box; box\n".into()),
                ("lib.pic".into(), "box\n".into()),
            ],
            ..Default::default()
        };
        let d = compile_with_options("copy \"a.pic\"\narrow", &opts).unwrap();
        assert_eq!(d.shapes.len(), 3);
        assert_eq!(
            compile_with_options("copy \"x/lib.pic\"", &opts)
                .unwrap()
                .shapes
                .len(),
            3
        );
        let e = compile_with_diagnostics("box\ncopy \"bad.pic\"\n", &opts).unwrap_err();
        assert_eq!(e.info.file.as_deref(), Some("bad.pic"), "{e:?}");
        assert_eq!(e.info.line, Some(2), "{e:?}");
        // a file that copies itself is an error, not a hang
        assert!(compile_with_options("copy \"loop.pic\"", &opts).is_err());
        // without files nothing changes
        let plain = CompileOptions {
            includes: IncludePolicy::Deny,
            ..Default::default()
        };
        assert!(compile_with_options("copy \"a.pic\"", &plain).is_err());
    }

    #[test]
    fn json_in_dir_resolves_copy_includes() {
        let dir = std::env::temp_dir().join(format!("rpic_json_copy_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("inc.pic"), "box wid 0.5 ht 0.5\n").unwrap();

        let j = compile_json_in_dir("copy \"inc.pic\"\ncircle", Some(dir.as_path()));
        let _ = std::fs::remove_dir_all(&dir);

        assert!(j.starts_with("{\"svg\":\"<svg"), "{j}");
        assert!(j.contains("<rect"), "{j}");
        assert!(j.contains("<circle"), "{j}");
        assert!(j.contains("\"diagnostics\":[]"), "{j}");
        assert!(!j.contains("\"error\""), "{j}");
    }

    #[test]
    fn json_error_info_uses_user_facing_tokens_and_spans() {
        let j = compile_json("bxo\n");

        assert!(
            j.contains("\"error\":\"1:1: expected an object, found `bxo`\""),
            "{j}"
        );
        assert!(j.contains("\"kind\":\"expected_token\""), "{j}");
        assert!(j.contains("\"line\":1"), "{j}");
        assert!(j.contains("\"col\":1"), "{j}");
        assert!(j.contains("\"end_col\":4"), "{j}");
        assert!(j.contains("\"found\":\"`bxo`\""), "{j}");
        assert!(j.contains("\"expected\":\"an object\""), "{j}");
        assert!(j.contains("\"hint\":\"did you mean `box`?\""), "{j}");
    }

    #[test]
    fn json_unterminated_string_points_at_opening_quote() {
        let j = compile_json("box wid 1\n  \"oops\n");

        assert!(j.contains("\"kind\":\"unterminated_string\""), "{j}");
        assert!(j.contains("\"line\":2"), "{j}");
        assert!(j.contains("\"col\":3"), "{j}");
    }

    #[test]
    fn json_eval_errors_get_structured_locations_when_possible() {
        let label = compile_json("box at A\n");
        assert!(label.contains("\"kind\":\"unknown_label\""), "{label}");
        assert!(label.contains("\"line\":1"), "{label}");
        assert!(label.contains("\"col\":8"), "{label}");
        assert!(label.contains("\"found\":\"A\""), "{label}");

        let ordinal = compile_json("box\nbox at 3rd box\n");
        assert!(
            ordinal.contains("\"kind\":\"ordinal_out_of_range\""),
            "{ordinal}"
        );
        assert!(ordinal.contains("\"line\":2"), "{ordinal}");
        assert!(ordinal.contains("\"col\":8"), "{ordinal}");
        assert!(ordinal.contains("\"found\":\"3\""), "{ordinal}");
        assert!(ordinal.contains("\"expected\":\"1..1\""), "{ordinal}");
    }

    #[test]
    fn json_eval_error_inside_include_names_the_file() {
        // #197: the failing reference's own tokens carry the span (and its
        // include provenance) — no re-lexing of the user source involved.
        let dir = std::env::temp_dir().join(format!("rpic_eval_incl_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("inc-eval.pic"), "# comment\nbox at Missing\n").unwrap();
        let j = compile_json_in_dir("circle\ncopy \"inc-eval.pic\"", Some(dir.as_path()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(j.contains("\"error\":\"unknown label `Missing`\""), "{j}");
        assert!(j.contains("\"kind\":\"unknown_label\""), "{j}");
        assert!(j.contains("\"file\":\"inc-eval.pic\""), "{j}");
        assert!(j.contains("\"line\":2"), "{j}"); // include-relative
        assert!(j.contains("\"col\":8"), "{j}");
    }

    #[test]
    fn json_deferred_parse_errors_keep_their_structure() {
        // #197: a parse error inside a dynamically-executed body used to be
        // flattened to kind "eval" with null position/found/hint.
        let j = compile_json("x = 1\nif x then { bxo }\n");
        assert!(j.contains("\"kind\":\"expected_token\""), "{j}");
        assert!(j.contains("\"line\":2"), "{j}");
        assert!(j.contains("\"col\":13"), "{j}");
        assert!(j.contains("\"found\":\"`bxo`\""), "{j}");
        assert!(j.contains("\"hint\":\"did you mean `box`?\""), "{j}");

        let f = compile_json("for i = 1 to 2 do { bxo }\n");
        assert!(f.contains("\"kind\":\"expected_token\""), "{f}");
        assert!(f.contains("\"hint\":\"did you mean `box`?\""), "{f}");
    }

    #[test]
    fn command_text_reaches_the_svg_only_for_a_trusted_source() {
        let src = "box\ncommand \"<g opacity=\\\"0.5\\\">\"\n\
                   for i = 1 to 2 do { command sprintf(\"<!-- %g -->\", i); circle }\n\
                   command \"</g>\"\n[ command \"<!-- in -->\"; box ]";
        // default: nothing copied, four notes (the block's included)
        let plain = compile_with_options(src, &CompileOptions::default()).unwrap();
        assert!(plain.raw.is_empty());
        assert_eq!(plain.notes.len(), 4);
        assert!(!to_svg(&plain).contains("<!--"));
        // trusted: in draw order, the block's text among the block's shapes
        let opts = CompileOptions {
            trust: Trust {
                raw_output: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let d = compile_with_options(src, &opts).unwrap();
        assert!(d.notes.is_empty());
        let svg = to_svg(&d);
        let at = |needle: &str| {
            svg.find(needle)
                .unwrap_or_else(|| panic!("{needle} in {svg}"))
        };
        assert!(at("<g id=\"s0\">") < at("<g opacity=\"0.5\">"));
        assert!(at("<g opacity=\"0.5\">") < at("<!-- 1 -->"));
        assert!(at("<!-- 1 -->") < at("<g id=\"s1\">"));
        assert!(at("<g id=\"s1\">") < at("<!-- 2 -->"));
        assert!(at("<g id=\"s2\">") < at("</g>\n<!-- in -->"));
        assert!(at("<!-- in -->") < at("<g id=\"s3\">"));
        // `sh` is its own switch: still a note here
        let d = compile_with_options("sh \"true\"\nbox", &opts).unwrap();
        assert_eq!(d.notes.len(), 1);
    }

    #[test]
    fn a_shape_inside_a_raw_group_leaves_unset_paint_to_it() {
        let opts = CompileOptions {
            trust: Trust {
                raw_output: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let src = "line\ncommand \"<g fill=\\\"red\\\" stroke=\\\"blue\\\">\"\n\
                   line right 1 then up 1\nline right 1 then up 1 outlined \"green\" shaded \"white\"\n\
                   command \"</g>\"\nline";
        let svg = to_svg(&compile_with_options(src, &opts).unwrap());
        let shape = |n: usize| {
            let from = svg.find(&format!("<g id=\"s{n}\">")).unwrap();
            &svg[from..from + svg[from..].find("</g>").unwrap()]
        };
        // before and after the group: as always
        for n in [0, 3] {
            assert!(shape(n).contains("stroke=\"black\""), "{svg}");
        }
        // inside: nothing the source did not say
        assert!(!shape(1).contains("fill="), "{svg}");
        assert!(!shape(1).contains("stroke="), "{svg}");
        assert!(shape(1).contains("stroke-width="), "{svg}");
        // what the source did say is kept
        assert!(shape(2).contains("stroke=\"green\""), "{svg}");
        assert!(shape(2).contains("fill=\"white\""), "{svg}");
        // the same source, not trusted: every shape as always
        let plain = to_svg(&compile(src).unwrap());
        assert_eq!(plain.matches("fill=\"none\" stroke=\"black\"").count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn sh_runs_only_for_a_trusted_source() {
        let dir = std::env::temp_dir().join(format!("rpic-sh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = "sh \"echo hi; echo x > made.txt\"\nsh sprintf(\"exit %g\", 3)\nbox";
        let mut opts = CompileOptions {
            base: Some(dir.clone()),
            ..Default::default()
        };
        let d = compile_with_options(src, &opts).unwrap();
        assert_eq!(d.notes.len(), 2);
        assert!(!dir.join("made.txt").exists());
        opts.trust.shell = true;
        let d = compile_with_options(src, &opts).unwrap();
        assert!(d.notes.is_empty());
        assert!(dir.join("made.txt").exists(), "ran in the base directory");
        assert_eq!(d.diagnostics, ["hi"]);
        assert_eq!(d.warnings.len(), 1);
        assert_eq!(d.warnings[0].kind, "sh_failed");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn sh_in_an_expression_and_the_file_it_writes() {
        let dir = std::env::temp_dir().join(format!("rpic-shx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // dpic: `( sh "…" )` is what C's `system` returns; -1 in safe mode
        let src = "x = ( sh \"exit 3\" )\ny = (sh \"true\") + 1\nprint x, y";
        let mut opts = CompileOptions {
            base: Some(dir.clone()),
            ..Default::default()
        };
        let d = compile_with_options(src, &opts).unwrap();
        assert_eq!(d.diagnostics, ["(-1,0)"]);
        assert_eq!(d.notes.len(), 2);
        opts.trust.shell = true;
        let d = compile_with_options(src, &opts).unwrap();
        assert_eq!(d.diagnostics, ["(768,1)"]);
        assert!(d.notes.is_empty() && d.warnings.is_empty());
        // dpictools' `copythru`: a command writes the file the next
        // statement copies, with the macro's arguments in the command
        let src = "define thru {\n sh \"echo 'box wid $1' \\\n  > made__\"\n copy \"made__\"\n \
                   sh \"rm -f made__\";}\nfor i = 2 to 3 do { thru(i) }\nprint last box.wid";
        let d = compile_with_options(src, &opts).unwrap();
        assert_eq!(d.diagnostics, ["3"]);
        assert_eq!(d.shapes.len(), 2);
        assert!(!dir.join("made__").exists());
        // a copy left for later inside an included file reads next to it
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/child.pic"), "copy \"late__\"\n").unwrap();
        let nested = "sh \"echo box wid 2 > sub/late__\"\ncopy \"sub/child.pic\"\n\
                      print last box.wid";
        let d = compile_with_options(nested, &opts).unwrap();
        assert_eq!(d.diagnostics, ["2"]);
        // a failed statement says how it ended, not the raw status
        let d = compile_with_options("sh \"exit 3\"", &opts).unwrap();
        assert!(
            d.warnings[0].message.contains("exit status: 3"),
            "{:?}",
            d.warnings
        );
        // not trusted: the file is missing where the source is read
        opts.trust.shell = false;
        let e = compile_with_options(src, &opts).unwrap_err();
        assert!(e.to_string().contains("made__"), "{e}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_page_holds_what_is_not_drawn() {
        // dpic: 2 in + its margin, whatever is seen
        let page = |src: &str| {
            let svg = to_svg(&compile(src).unwrap());
            let at = svg.find("viewBox=\"").unwrap() + 9;
            svg[at..at + svg[at..].find('"').unwrap()].to_string()
        };
        assert_eq!(
            page("circle\nbox invis wid 2 ht 2 at last circle"),
            "0 0 195.2 195.2"
        );
        assert_eq!(page("circle\n[] wid 2 ht 2"), "0 0 243.2 195.2");
        assert_eq!(page("circle\narc invis rad 2"), "0 0 243.2 219.2");
        // a continued invisible path, whole
        assert_eq!(
            page("line invis right 1\ncontinue right 2"),
            page("line invis right 3")
        );
        // the room a block reserves is one of its shapes in the scene
        let scene = scene_json(
            &compile("circle\n[] wid 2 ht 2").unwrap(),
            &Default::default(),
        )
        .json;
        assert!(scene.contains("\"kind\":\"block\""), "{scene}");
        // the box of an arc is exact: a quarter turn of radius 1 is 1 × 1
        assert_eq!(page("arc rad 1"), "0 0 99.2 99.2");
        let d = compile("B: [arc rad 0.5 from (0,0) to (0.3,0.6)]\nprint B.ht").unwrap();
        assert_eq!(d.diagnostics, ["1"]);
    }

    #[test]
    fn a_backslash_escapes_only_the_quote() {
        // dpic: in `\\\\"` the second backslash still takes the quote
        let d =
            compile(".PS\nprint \"a\\\\\"b\"\nprint \"c\\\\d\"\nprint \"g\\\"h\"\n.PE").unwrap();
        assert_eq!(d.diagnostics, ["a\\\"b", "c\\\\d", "g\"h"]);
        // the same in the raw text of a directive
        let opts = CompileOptions {
            trust: Trust {
                raw_output: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let d = compile_with_options("command \"a\\\\\";b\"\nbox", &opts).unwrap();
        assert_eq!(d.raw[0].text, "a\\\";b");
    }

    #[test]
    fn same_puts_back_the_heads_written_before_it() {
        // dpic: `same` replaces what stands before it — heads too, and a
        // line without heads takes the head away; what follows it stands
        let heads = |src: &str| {
            compile(src)
                .unwrap()
                .shapes
                .iter()
                .map(|s| match s {
                    ir::Shape::Path { arrows, .. } | ir::Shape::Spline { arrows, .. } => *arrows,
                    _ => ir::Arrowheads::None,
                })
                .collect::<Vec<_>>()
        };
        use ir::Arrowheads::{Both, End, None, Start};
        assert_eq!(heads("line ->; line <- same"), [End, End]);
        assert_eq!(heads("line <-; line -> same"), [Start, Start]);
        assert_eq!(heads("line; line -> same"), [None, None]);
        assert_eq!(heads("line ->; line same <-"), [End, Start]);
        assert_eq!(heads("arrow <->; arrow <- same"), [Both, Both]);
        assert_eq!(heads("spline -> right then up; spline same"), [End, End]);
    }

    #[test]
    fn a_line_of_tex_runs_to_the_end_of_the_line() {
        // dpic copies the rest of the line out unread: a `;` in it
        // separates nothing
        let n = |src: &str| compile(src).unwrap().shapes.len();
        assert_eq!(n("box; \\it x; circle"), 1);
        assert_eq!(n("box; \\text{a; b}\ncircle"), 2);
        assert_eq!(n("\\sf x; box\ncircle"), 1);
        assert_eq!(n("box; circle; \\rm y; box; box\nellipse"), 3);
    }

    #[test]
    fn skipped_directives_are_notes_not_warnings() {
        // #481: said once per place, with its position; a source without
        // them has no `notes` key at all.
        let v: serde_json::Value = serde_json::from_str(&compile_json(
            "box\nfor i = 1 to 3 do { sh \"date\" }\nif 0 then { command \"x\" }\ncommand \"<g>\"",
        ))
        .unwrap();
        assert_eq!(v["warnings"].as_array().unwrap().len(), 0);
        let notes = v["notes"].as_array().unwrap();
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert_eq!(notes[0]["kind"], "skipped_directive");
        assert_eq!(notes[0]["line"], 2);
        assert!(notes[0]["message"].as_str().unwrap().contains("`sh`"));
        assert_eq!(notes[1]["line"], 4);
        assert!(notes[1]["hint"].as_str().unwrap().contains("mono"));
        assert!(!compile_json("box").contains("\"notes\""));
    }

    #[test]
    fn json_success_bundle_reports_warnings() {
        let attr = compile_json("box \"a\" dashd\n");
        assert!(attr.contains("\"warnings\":[{"), "{attr}");
        assert!(attr.contains("\"kind\":\"ignored_attribute\""), "{attr}");
        assert!(attr.contains("\"found\":\"dashd\""), "{attr}");
        assert!(
            attr.contains("\"hint\":\"did you mean `dashed`?\""),
            "{attr}"
        );

        let anim = compile_json("box\nanimate 1st box with \"zoom\"\n");
        assert!(
            anim.contains("\"kind\":\"unknown_animation_effect\""),
            "{anim}"
        );
        assert!(anim.contains("\"found\":\"zoom\""), "{anim}");
        assert!(anim.contains("\"line\":2"), "{anim}");
    }

    #[test]
    fn circuits_library_compiles_and_draws() {
        let src = format!(
            "{}\nA:(0,0); B:(1.6,0); C:(3,0)\nresistor(A,B)\ncapacitor(A,B)\ninductor(A,B)\n\
             diode(A,B)\nbattery(A,B)\nground(A)\ndot(A)\nwire(A,B)\n\
             and_gate(C)\nor_gate(C)\nnand_gate(C)\nnor_gate(C)\nxor_gate(C)\n\
             xnor_gate(C)\nbuffer(C)\nnot_gate(C)\n\
             opamp(C)\nnpn(C)\npnp(C)\nac_source(A,B)\nswitch(A,B)\n\
             potentiometer(A,B)\ntransformer(C)\n\
             nmos(C)\npmos(C)\ncurrent_source(A,B)\nvsource_ctrl(A,B)\n\
             isource_ctrl(A,B)\nled(A,B)\nphotodiode(A,B)\nzener(A,B)\n\
             clabel(A,\"x\")\nterminal(A)\nvdd(A)\nantenna(A)\ncurrent(A,B)\n\
             voltage(A,B)\nlamp(A,B)\nfuse(A,B)\n\
             voltmeter(A,B)\nammeter(A,B)\nohmmeter(A,B)\nmeter(A,B,\"X\")\n\
             crystal(A,B)\nspeaker(A,B)\nhop(A,B)\nspdt(A,B,C)\n\
             iec_resistor(A,B)\nvoltage_source(A,B)\npushbutton(A,B)\nrelay(A,B)\n\
             thermistor(A,B)\nmotor(A,B)\ngenerator(A,B)\nbell(A,B)\n\
             ieee_and(C)\nieee_or(C)\nieee_xor(C)\nieee_buf(C)\niecgate(C,\"x\")\n\
             varistor(A,B)\ntline(A,B)\nbus(A,B)\n\
             polcap(A,B)\nvarcap(A,B)\nvarind(A,B)\nschottky(A,B)\nldr(A,B)\n\
             spark_gap(A,B)\nchassis_ground(A)\nsignal_ground(A)\n\
             njfet(C)\npjfet(C)\nphototransistor(C)\nic_block(C,\"x\")\nmux(C)\n\
             solar_cell(A,B)\nmicrophone(A,B)\nthermocouple(A,B)",
            CIRCUITS
        );
        let d = compile(&src).expect("circuit library should compile");
        assert!(!d.shapes.is_empty());
    }
}
