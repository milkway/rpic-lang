# dpic Compatibility Audit

Status: working notes for issue #128; raw backend policy decided in #129.

rpic remains Kernighan-first, with dpic as the practical oracle. This document
tracks dpic language and backend features that are easy to confuse with rpic
extensions, especially around color, fill, backend command snippets, and path
closure.

## Current Findings

| Feature | dpic source/behavior | rpic status | Decision |
| --- | --- | --- | --- |
| `shaded "color"` | Native color attribute in `dpic.y` (`object Xcolrspec stringexpr`). SVG emits `fill="..."` for closed objects and filled linear objects. | Supported. For open objects, `shaded` sets `fill_open`. | Keep as compatibility feature. |
| `outlined "color"` | Native color attribute. SVG uses the string as stroke color where the object can be outlined. | Supported. | Keep as compatibility feature. |
| `colored "color"` / `color "color"` | dpic stores both shade and outline for objects that support both. For open lines, the practical SVG behavior is stroke/arrowhead color, not a filled area. | Supported. rpic records fill and stroke but does not enable open-area fill for `colored`, matching dpic's line behavior. | Keep as compatibility feature. |
| `rgbstring(r,g,b)` | Not a dpic lexer token or builtin. It is defined in `examples/sources/dpictools.pic`, with an SVG branch producing `rgb(R,G,B)`. | Supported: static backend `if dpicopt == optSVG` folds before parsing, so copied `dpictools.pic` can define `rgbstring` before `shaded rgbstring(...)` is parsed. | Compatibility fix, not an rpic extension. |
| backend option strings in `shaded` | dpic passes backend-specific strings through to PGF/PSTricks/etc. For SVG, strings are color values. | SVG color strings are passed through. TikZ/PSTricks option lists are not parsed into native SVG style. | Leave backend-option parsing to #116 unless a dpic SVG parity bug appears. |
| `command "..."` | Native dpic element that emits raw backend text. dpic examples use it for TeX/PSTricks/SVG snippets. | Skipped by default and reported as a note (`skipped_directive`, #481). Copied into the SVG as written when the embedder sets `Trust::raw_output` (CLI `--raw-output`). | **Policy (#129, amended by DECISIONS E5)**: off unless asked for. See [Raw backend policy](#raw-backend-policy). |
| `sh "..."` | Native dpic shell escape. | Skipped by default and reported as a note (`skipped_directive`, #481). Run with the system shell when the embedder sets `Trust::shell` (CLI `--allow-sh`); never under wasm. | **Policy (#129, amended by DECISIONS E5)**: off unless asked for. See [Raw backend policy](#raw-backend-policy). |
| `close` path command | Not a dpic command in 2025.08.01. `line right then up close` reports `close` as a missing variable. | Implemented as an explicit rpic extension on `line`, inspired by Pikchr. It remains contextual so classic variable uses still work. | Keep documented outside dpic parity. Use explicit final segments for classic/dpic-compatible input. |
| `xslanted` / `yslanted` | Not native tokens in dpic 2025.08.01. `dpictools.pic` provides a `slantbox(wid,ht,xslant,yslant,attributes)` macro. | No native attributes. Macro-style slanted boxes work when written as paths/macros. | Do not add native attributes under dpic parity. Revisit only as an explicit extension. |
| `opacity <expr>` | Not a dpic core attribute. Some dpic docs show backend-specific strings such as PGF `shaded "orange, opacity=0.5"`. | rpic extension from #118: fill-only opacity via SVG `fill-opacity`. | Keep separate from `shaded` color strings; broader style syntax belongs to #116. |

## Verified Cases

### dpictools `rgbstring`

Input:

```pic
.PS
copy "/private/tmp/dpic-2025.08.01/examples/sources/dpictools.pic"
circle shaded rgbstring(1,0.84,0) outlined "black"
.PE
```

dpic 2025.08.01 emits SVG with:

```svg
<circle fill="rgb(255,214,0)" stroke="black" ... />
```

rpic now emits:

```svg
<circle ... fill="rgb(255,214,0)" stroke="black" ... />
```

The key fix is not a special `rgbstring` builtin. It is static folding of the
dpic backend guard `if dpicopt == optSVG then { ... }`, allowing the copied
macro definition to exist before the following object is parsed.

### dpic Has No `close`

Input:

```pic
.PS
line right then up close shaded "yellow"
.PE
```

dpic 2025.08.01 reports `Variable not found` / `Search failure for "close"`.
This is not a dpic parity feature. rpic implements `close` only as an explicit
extension on `line`, following Pikchr's polygon idiom. Polygonal paths that
must remain classic/dpic-compatible should still be closed in pic style:

```pic
line from A to B then to C then to A shaded "yellow"
```

## Raw Backend Policy

Decided in #129. rpic treats dpic's raw backend directives as **tolerated,
silent no-ops**:

- **`sh "..."` is never executed** — permanently, and not behind any flag. A
  picture-description language has no business running a shell; rendering a
  `.pic` file from an untrusted source must always be safe. The directive is
  tolerated (not an error) because dpic corpus sources use it
  (`manual/man19`, `manual/man31`, `sources/basictests`, `sources/arcs`,
  `sources/diag6`) and only need it to parse, not to run.
- **`command "..."` raw text is never injected** into the SVG/PNG/PDF output.
  rpic's SVG is structured — stable `s<N>` shape ids drive the GSAP animation
  layer, and PNG/PDF rasterize from that same tree — so unvalidated raw
  snippets could silently corrupt every backend. dpic uses `command` mostly
  for TeX/PSTricks lines that are meaningless in rpic's native SVG anyway.
- Both parse as true no-ops: no shapes, no diagnostics, no effect on the
  current position or direction. Geometry flows across them unchanged.
- Styling needs that dpic solved with raw `command` snippets belong to the
  structured style extension work (#116); TeX/LaTeX labels belong to #115 as
  their own layer. If #116 ever leaves a real gap, a raw-SVG escape hatch
  would need its own explicit, opt-in design — it must not ride in through
  dpic parity.

### Amendment: opt-in for a trusted source (DECISIONS E5)

The defaults above stand. An embedder that trusts the source can turn each
directive on by itself: `CompileOptions::trust` = `Trust { shell,
raw_output }`, CLI `--allow-sh` and `--raw-output`. Then `sh "…"` runs with
the system shell in the directory `copy` resolves against (what it prints
joins the `print` stream, a non-zero exit is an `sh_failed` warning), and
`command "…"` is written to the SVG unescaped, just before the next shape.
Neither is reachable from the wasm build's `sh`, and no binding turns them
on: a service that renders other people's sources is exposed to nothing
new. With a directive on, its note is not emitted.

## Geometry parity round (2026-12-17, #518/#519)

Every corpus figure and every Circuit_macros 10.8 example was rendered by
rpic and by `dpic -v`, text left out, and the ink compared (4 px at 192
dpi). Before and after:

| Set | dpic renders | agree before | agree after |
| --- | --- | --- | --- |
| `examples/dpic` | 56 | 51 | 52 (of the 4 left, `man26` and `man28` are text only, which the measure cannot read) |
| `examples/figuras` | 45 | 41 | 45 |
| Circuit_macros examples from m4 | 111 | 87, nine of them only after a uniform rescale | 98, none rescaled |

What changed, each rule read from `dpic -v`:

- A text object moves with its justification, and is centred on the
  current position when it has no `at`.
- Justified text says which point of a box, circle, ellipse, arc or block
  `at` names; placement attributes are read in order and the last decides.
- An arc drawn `to` a point leaves the direction alone; a direction word on
  a free arc keeps centre and start; a free arc honours `at` and `with`.
- `[ … ] ht h wid w` sizes the block.
- A line that carries an arrowhead takes room for one at the end of every
  segment in the size of its block.
- Inside one segment, direction words and `to P` make one end point.
- Macro arguments are read only when `(` stands against the name.
- The fit to `maxpswid`/`maxpsht` does not count glyph widths.
- `print` writes six decimals.

Left as they are, on purpose or for later:

- The canvas grows to show text; dpic gives a string no width and lets it
  hang over the edge. Geometry is not affected.
- `arc up cw` (turn word after the direction word): dpic starts the arc away
  from the current position. rpic reads it as `arc cw up`.
- `print` above about 1e9: dpic's digits carry rounding noise.
- A negative `ht`/`wid` on a block: dpic keeps the sign (`B.n` ends up
  below `B.s`); rpic takes the magnitude.
- `arcs.pic`: a block holding an arc with heads is 0.004 in off.
- `Btree.m4`, `Csource.m4`: a few pixels at one edge; not traced.
- `man47.pic` draws with unseeded `rand()`.
- Eleven Circuit_macros examples do not compile yet: `Buttons`,
  `Consumption`, `EVplugs`, `Heathkit`, `Loglog`, `Mixer`, `Plate`, `csc`,
  `ex09`, `rotatetext`, `worm`.

## Follow-up Candidates

| Candidate | Priority | Notes |
| --- | --- | --- |
| Raw backend `command`/`sh` parity policy | Done | Policy decided in #129: permanent skip-only no-ops, `sh` never executed. Documented above. Since #481 each skipped directive that is reached leaves a note: the `notes` array of `--json` (absent when empty), a `note:` line on the CLI's stderr. Notes are not warnings, so the corpus stays warning-clean. |
| Style/CSS/gradients | High | Track in #116. Should not overload dpic `shaded` color strings unless the syntax is explicit and backend-stable. |
| TeX/LaTeX labels | Medium | Track in #115. Backend raw commands and TeX labels interact, but should remain separate from geometry parity. |
| Native `close` extension | Done | Implemented as a contextual `line` attribute inspired by Pikchr; documented in `docs/extensions.md`. |
| Native slanted box attributes | Low | Prefer macro/path idioms unless a small explicit extension is justified. |
