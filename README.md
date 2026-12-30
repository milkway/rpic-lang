<p align="center">
  <img src="assets/logo.svg" alt="rpic logo — a lowercase r annotated like an engineering blueprint, drawn in rpic itself" width="110">
</p>

<h1 align="center">rpic</h1>

<p align="center">
  <strong>A modern reimplementation of the <a href="https://en.wikipedia.org/wiki/Pic_language">pic</a> picture-drawing language in Rust —<br>
  SVG / PNG / PDF output, GSAP animation, and a native circuit-element library.</strong><br>
  <sub>Even the logo is a pic program: <a href="assets/logo.pic">assets/logo.pic</a>, rendered by rpic.</sub>
</p>

<p align="center">
  pic is the language of <strong>Brian W. Kernighan</strong>. rpic follows the grammar, the tokens and the SVG behaviour of
  <a href="https://gitlab.com/aplevich/dpic"><strong>dpic</strong></a> by <strong>J. D. (Dwight) Aplevich</strong>, the reference implementation of pic,<br>
  and its circuit library is modelled on his <a href="https://gitlab.com/aplevich/circuit_macros"><strong>circuit_macros</strong></a>.
  See <a href="ACKNOWLEDGMENTS.md">ACKNOWLEDGMENTS.md</a>.
</p>

> rpic is an independent project, not affiliated with, maintained by or
> endorsed by the authors of pic, dpic, circuit_macros or pikchr.
> It was written with the assistance of AI coding tools.

<p align="center">
  <strong>📖 Documentation: <a href="https://rpic.dev">https://rpic.dev</a></strong> — language tour, every extension with live examples, spec and the pic-family history.
</p>

<p align="center">
  <a href="https://github.com/milkway/rpic-lang/actions/workflows/ci.yml"><img src="https://github.com/milkway/rpic-lang/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/milkway/rpic-lang/releases"><img src="https://img.shields.io/github/v/release/milkway/rpic-lang?sort=semver&display_name=tag" alt="Release"></a>
  <a href="https://crates.io/crates/rpic-cli"><img src="https://img.shields.io/crates/v/rpic-cli?label=crates.io&color=informational" alt="crates.io"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-BSD--2--Clause-blue.svg" alt="License"></a>
  <a href="https://pypi.org/project/rpiclang/"><img src="https://img.shields.io/pypi/v/rpiclang?label=PyPI&color=informational" alt="PyPI"></a>
  <a href="https://www.npmjs.com/package/@strategicprojects/rpic"><img src="https://img.shields.io/npm/v/%40strategicprojects%2Frpic?label=npm&color=informational" alt="npm"></a>
  <img src="https://img.shields.io/badge/rust-edition%202024-orange.svg" alt="Rust 2024">
  <a href="https://doi.org/10.5281/zenodo.21209915"><img src="https://img.shields.io/badge/DOI-10.5281%2Fzenodo.21209915-blue.svg" alt="DOI"></a>
</p>

<p align="center">
  <img src="assets/pipeline.svg" alt="A pic diagram rendered by rpic" width="620">
</p>

> The figure above is rendered by `rpic` from this source — the very example
> Brian Kernighan used to introduce pic in 1982:
>
> ```pic
> ellipse "document"; arrow; box "PIC"; arrow
> box "TBL/EQN" "(optional)" dashed; arrow
> box "TROFF"; arrow; ellipse "typesetter"
> ```

## Why rpic

`rpic` keeps Kernighan's original pic paradigm — you describe a drawing by
*"walking around a plane dropping primitives"*, with relative positioning,
default dimensions, compass corners, ordinals, blocks and macros — and brings it
to the modern web era:

- **SVG / PNG / PDF**, all **pure-Rust** — no troff, no LaTeX, no ImageMagick,
  no system libraries.
- **Fast**: single-digit-millisecond cold renders, flat with diagram size —
  ~80× faster than mermaid-cli in a docs pipeline
  ([benchmark](https://rpic.dev/docs/performance/), reproducible via
  [`tools/bench`](tools/bench)).
- A **declarative animation** layer (`animate …`) that plays in the browser
  with [GSAP](https://gsap.com/) — enter/exit effects (fade, pop, draw, slide),
  motion along a path, colour highlights, shape morphs, block staggering and a
  scroll-scrub hint, all emitted as a plain JSON timeline.
- A native **circuit-element library** (79 elements) — a from-scratch
  re-imagining of `circuit_macros`.
- **Real typography**: per-string `bold` / `italic` / `mono`, any font family
  and size, `rotated` labels, and native `rgb()` / `0xRRGGBB` colours (and quoted `"#rrggbb"`) — all
  feeding the layout so `fit` and bounding boxes stay correct.
- **Built for editors**: structured diagnostics with exact spans and
  did-you-mean hints, per-object geometry in the `--json` output (`objects`:
  kind, bbox, source span), and a fixed-canvas mode for a stable viewBox —
  a base visual editors can build on without DOM heuristics.
- **A scene output** (`--scene`): the resolved draw list as versioned,
  device-independent JSON — final geometry in inches, cubic-Bézier curves,
  descriptor style, text as text — so new backends (GeoJSON, TikZ, Canvas 2D)
  can be built without reimplementing pic. See [`docs/scene.md`](docs/scene.md).
- **Safe on untrusted input**: the parser and evaluator are hardened against
  malformed or adversarial source — bounded recursion and expression depth,
  configurable loop/shape budgets, and XML-escaped output — so an app can
  compile pasted or shared `.pic` without crashing, hanging, or emitting
  unsafe SVG. (m4 expansion, opt-in, has no macro-call limit unless the
  embedder sets `call_limit`.) Every binding, down to the C ABI, turns a fault into an error
  rather than aborting the host.
- One core, **many targets**: a native CLI, WebAssembly, and bindings for
  **Python**, **R**, **JavaScript/TypeScript**, and **C**.

The compatibility rule is deliberately **Kernighan-first**: the 1982 paper and
manual set the language philosophy and the meaning of classic pic constructs.
When the texts leave room for interpretation, `dpic` is the practical oracle:
we compare against `dpic -v`, keep its well-tested geometry and macro behavior
in view, and document any intentional rpic extension separately.

## The language

```pic
.PS
boxht = 0.3; boxwid = 0.6
A: box "input"
arrow
B: box "process" fill 0.9
arrow
ellipse "output"
arc -> from A.n to last ellipse.n
.PE
```

Primitives: `box circle ellipse arc line arrow move spline` + text. Positioning:
named labels, compass corners (`.n .ne .center …`), ordinals (`last`,
`2nd last box`), `with … at`, fractions (`1/3 between A and B`), blocks `[ … ]`.
Programmability: `define` macros with `$1…$9`, `for`, `if`, `sprintf`,
environment variables.

Explicit rpic extensions — `margin`, `canvas`, `fit`, `behind`, `close`, `brace`,
`hatch`, `gradient`, `opacity`, `class` hooks, `dot`, `thin` strokes, font
attributes (`bold`/`italic`/`mono`/`font`/`fontsize`/`big`/`small`), `rotated` &
`aligned` labels, `rgb()`/`0xRRGGBB` colour literals (also held in variables or
computed), **`texlabels`**
(KaTeX-grade TeX math in labels, rendered natively) and the `animate` layer —
are opt-in and inert for classic pic/dpic-compatible input. Each has a page with live
examples at [rpic.dev](https://rpic.dev/docs/extensions/margin); the design
notes live in [`docs/extensions.md`](docs/extensions.md).

## Outputs

```sh
rpic diagram.pic                       # SVG to stdout
rpic --png --scale 2 -o out.png diagram.pic
rpic --pdf -o out.pdf diagram.pic
rpic -c circuit.pic                    # load the circuit-element library
rpic -t paper.pic                      # typeset $…$ labels as TeX math
rpic --json diagram.pic                # {svg, animations, diagnostics, warnings, objects, places?, passthrough?, notes?, interactions?, scroll?}
                                       # places: Label: position points (+ block path inside [ ])
                                       # passthrough: troff `.` lines; `+` continuation lines join their entry (text has \n, + end_line)
rpic --scene diagram.pic               # the resolved draw list as versioned JSON (docs/scene.md)
rpic --json=all diagram.pic            # the compile bundle + the scene
rpic --geojson map.pic                 # the drawing georeferenced: GeoJSON, WGS84 (docs/geopic.md)
rpic --html -o page.html animated.pic  # one HTML file: SVG + player inline; an animated page loads GSAP from a CDN
m4 svg.m4 fig.m4 | rpic > fig.svg      # reads standard input when no file is given (or the file is `-`)
rpic -I "$CM" svg.m4 fig.m4 > fig.svg  # the same with the built-in m4: a *.m4 source (or --m4) is expanded first
rpic --allow-sh --raw-output fig.pic   # for a source you trust: run `sh "…"` and let `print "…" > "file"` write its file; write `command "…"` into the SVG (off by default)
rpic --version                         # `rpic X.Y.Z` (also -V); -h / --help lists every flag
```

`--html` writes a single page that plays the drawing's
[`animate`](docs/extensions.md#declarative-animation) timeline on open: the
SVG, the manifest and the player are inlined, and GSAP (plus **only** the
plugins the used effects need) is pulled from a pinned, integrity-checked CDN
tag. A drawing with neither animations nor `draggable` objects becomes a
plain static page with no scripts at all.

## Examples

A gallery of diagrams from the dpic distribution — including reproductions of
**Brian Kernighan's** original pic-manual figures — rendered by rpic itself lives
in [`examples/dpic/`](examples/dpic). Each figure's `.pic` is paired with its rendered
`.svg` (`3d/libdp3D.pic` is a library the cube copies, not a figure), with full credits and a parity matrix in
[`examples/dpic/STATUS.md`](examples/dpic/STATUS.md).

```sh
rpic --svg examples/dpic/manual/man16.pic -o man16.svg
```

[`examples/figuras/`](examples/figuras) collects circuit_macros figures from
**André Leite's** personal collection, rendered by rpic.
[`examples/lib3d/`](examples/lib3d) shows 3D drawings (axonometric projection,
à la circuit_macros' `lib3D`) rendered to flat SVG.

## Animation (GSAP)

A declarative extension, faithful to pic's style:

```pic
box "A"; arrow; box "B"
animate 1st box   with "pop"   for 0.4
animate 1st arrow with "draw"
animate 2nd box   with "fade"  after 1st arrow delay 0.2
```

The full effect palette:

| Effect | What it does |
|--------|--------------|
| `fade` / `pop` / `draw` | opacity / scale-in / stroke-on entrances |
| `slide` | translate in from a compass direction (`from left`) |
| `move` | travel along another object's path (`along L`) |
| `highlight` | recolour + pulse the outline (`to "crimson"`) |
| `morph` | tween the outline into another shape (`into B`) |
| `type` | reveal a label a character (or `by word`) at a time — a typewriter |
| `scramble` | glyphs cycle through random characters and resolve — a decode reveal |
| `wiggle` | a quick oscillating shake that returns to rest — "look here" (`wiggles 6`) |

```pic
"Describe the picture." at (0,0);   animate last with "type" for 1.4
box "SECRET" fit at (0,-0.6);       animate last with "scramble" for 1.2
```

An entrance can play as an exit with **`out`**, loop with **`repeat`/`yoyo`**,
take a custom **`ease`**, or fan across a block's children with **`stagger`**;
**`animate scroll`** hints the host to scrub the timeline on scroll. Timing is
sequential by default, or absolute (`at`) / relative (`after`), with an optional
`delay`. Separately, **`draggable <obj> [inertia] [bounds B] [x|y]`** makes an
object grabbable in the browser (GSAP Draggable) — interaction rather than a
timeline, so it's its own directive.

This compiles to an SVG plus a flat JSON manifest (`{id, effect, start,
duration, …}`, and `interactions` for `draggable`); the browser layer turns it
into a GSAP timeline. Full reference:
[rpic.dev/docs/extensions/animate](https://rpic.dev/docs/extensions/animate).
Try it in the **playground**:

```sh
./web/build.sh && (cd web && python3 -m http.server 8080)   # http://localhost:8080
```

## Circuit library

Enable with `-c`, or in-source with `copy "circuits"` (the analog of
`texlabels = 1` for `-t`). Two-terminal elements take two named points;
centered devices take one and expose their terminals as variables.

```pic
.PS
SW:(0,0); NW:(0,1.4); NE:(2.6,1.4); SE:(2.6,0)
battery(SW,NW); resistor(NW,NE); capacitor(NE,SE); inductor(SE,SW)
.PE
```

<p align="center">
  <img src="assets/rlc.svg" alt="RLC circuit" height="150">
  &nbsp;&nbsp;
  <img src="assets/logic.svg" alt="Logic gates" height="150">
</p>

**79 elements** across analog parts, distinctive & IEEE logic gates, BJT/MOSFET/
JFET transistors, op-amps, sources, meters, transducers, grounds and
annotations. See [`crates/core/src/std/circuits.pic`](crates/core/src/std/circuits.pic).

## Install

```sh
# from source (any platform; Rust 1.89 or newer)
cargo install --git https://github.com/milkway/rpic-lang rpic-cli

# Homebrew (macOS / Linux)
brew install milkway/rpic/rpic

# winget (Windows)
winget install milkway.rpic

# Scoop (Windows)
scoop install https://raw.githubusercontent.com/milkway/rpic-lang/main/packaging/scoop/rpic.json

# Debian/Ubuntu (x86_64) — download the .deb from the Releases page, then:
sudo dpkg -i rpic-cli_*_amd64.deb
```

The [latest release](https://github.com/milkway/rpic-lang/releases/latest)
also has `rpic` as a single file: Linux (x86_64, static), macOS (arm64 and
x86_64) and Windows (x86_64, `rpic.exe` in a `.zip`).

Prebuilt binaries for macOS / Linux / Windows are attached to each
[release](https://github.com/milkway/rpic-lang/releases). See
[`CHANGELOG.md`](CHANGELOG.md) for what changed in each version.

## Language bindings

### Python — [`bindings/python`](bindings/python)

```sh
pip install rpiclang          # distribution name; the module is `rpic`
```

```python
import rpic
svg = rpic.render_svg('box "hi"; arrow; circle "x"')
open("out.png", "wb").write(rpic.render_png('box "hi"', scale=2.0))
bundle = rpic.compile('box\nanimate last box with "pop"')
# bundle["diagnostics"] = pic `print` output; bundle["warnings"] = structured
# warnings; errors raise rpic.CompileError with the diagnostic on `exc.info`
```

### R — [milkway/rpic-r](https://github.com/milkway/rpic-r) (separate repo)

```r
remotes::install_github("milkway/rpic-r")
rpic::rpic_svg('A:(0,0); B:(2,0)\nresistor(A,B)', circuits = TRUE)
rpic::rpic_register_knitr()        # ```{rpic} chunks in R Markdown / Quarto
```

### JavaScript / TypeScript — [`bindings/js`](bindings/js)

```js
import * as rpic from '@strategicprojects/rpic';
await rpic.ready();                      // or ready(undefined, { math: true })
const { svg, animations, diagnostics, warnings, objects } = rpic.compile('box "A"; arrow; box "B"');
rpic.animate(stage, animations, gsap);   // GSAP timeline
```

The default wasm is lean; `ready(undefined, { math: true })` lazy-loads a
math-enabled build so `texlabels` typeset `$…$` labels in the browser.
Compile errors throw with structured `err.errorInfo` (span, kind,
did-you-mean hint) for editor integrations.

## Agent Skill

[`skills/rpic`](skills/rpic) is an [Agent Skill](https://agentskills.io): it
teaches a coding agent to write pic, render it with `rpic`, look at the
result and deliver the source with its figure — diagrams, circuit
schematics (the `-c` library or Circuit_macros in m4) and drawings placed on
a map.

```sh
# Claude Code: this repository is a plugin marketplace
/plugin marketplace add milkway/rpic-lang
/plugin install rpic@milkway
# or in one step (Claude Code 2.1.275 or newer)
/plugin install rpic --marketplace milkway/rpic-lang

# without the plugin system: the folder is the skill
git clone --depth 1 https://github.com/milkway/rpic-lang
cp -r rpic-lang/skills/rpic ~/.claude/skills/rpic

# claude.ai: zip the folder and upload it under Customize → Skills
(cd rpic-lang/skills && zip -r rpic.zip rpic)
```

The same marketplace lists the skills of the two tools beside rpic:
`/plugin install dune-spice@milkway` ([dune](https://github.com/milkway/dune),
circuit simulation) and `/plugin install rm4-macros@milkway`
([rm4](https://github.com/milkway/rm4), m4).

The skill needs the `rpic` binary on the `PATH` (see [Install](#install)).
CI renders every example in it with the engine of the same commit.

## Build from source

```sh
cargo build --release      # CLI in target/release/rpic
cargo test                 # full test suite
```

| Path | What |
|------|------|
| `crates/core` | engine: lexer, parser, eval, IR, SVG backend, `std/circuits.pic` |
| `crates/render` | PNG/PDF (resvg, svg2pdf) |
| `crates/cli` | the `rpic` binary |
| `crates/capi` | stable C ABI (`rpic.h`) |
| `crates/wasm` | WebAssembly bindings |
| `bindings/{python,js}` | Python & JS/TS bindings (R lives at [milkway/rpic-r](https://github.com/milkway/rpic-r)) |
| `web/` | browser playground (GSAP) |
| `packaging/` | deb / Homebrew / Scoop config |

## How to cite

If you use `rpic` in academic work, please cite it via its
[Zenodo record](https://doi.org/10.5281/zenodo.21209915). The concept DOI
[10.5281/zenodo.21209915](https://doi.org/10.5281/zenodo.21209915) always
resolves to the latest release; each version also has its own DOI. GitHub's
“Cite this repository” reads [`CITATION.cff`](CITATION.cff) for BibTeX/APA.

```bibtex
@software{leite_rpic,
  author    = {Leite, André},
  title     = {{rpic: the pic picture-drawing language, reimplemented in Rust}},
  publisher = {Zenodo},
  doi       = {10.5281/zenodo.21209915},
  url       = {https://rpic.dev}
}
```

## Philosophy

rpic follows the Unix way of building software, as Brian Kernighan tells it
in *UNIX: A History and a Memoir*: one program for one job, output that
another program can read, plain text as the format, a little language in
place of code, and tools in place of effort.

- **One thing.** pic in, a picture out. m4 ([rm4](https://github.com/milkway/rm4)),
  maps (`geopic-core`) and circuit simulation
  ([dune](https://github.com/milkway/dune)) are separate programs.
- **A filter.** `m4 … | rpic --svg > fig.svg`: the picture on standard
  output, messages on standard error, no questions asked; `--json`,
  `--scene` and `--geojson` for the programs that come after.
- **Text.** A picture is a file you can read, `diff` and generate.
- **Compatibility.** Classic pic means what it always meant, with dpic as
  the reference; every extension is opt-in and costs nothing when unused.

The whole of it, and where we fall short, is in [PHILOSOPHY.md](PHILOSOPHY.md)
and at [rpic.dev/docs/philosophy](https://rpic.dev/docs/philosophy/).

## Acknowledgments

`rpic` stands on the shoulders of giants — see [ACKNOWLEDGMENTS.md](ACKNOWLEDGMENTS.md):
**Brian W. Kernighan** (pic), **Dwight Aplevich**
([dpic](https://gitlab.com/aplevich/dpic),
[circuit_macros](https://gitlab.com/aplevich/circuit_macros)), and
**D. Richard Hipp** ([pikchr](https://pikchr.org)).

## License

[BSD-2-Clause](LICENSE).
