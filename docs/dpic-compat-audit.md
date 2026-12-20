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
copy "dpictools.pic"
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

Decided in #129, amended by #481 (notes) and DECISIONS E5 (opt-in). By
default rpic neither runs nor copies dpic's raw backend directives:

- **`sh "..."` is not executed by default.** Rendering a `.pic` file from an
  untrusted source must be safe. The directive parses (dpic corpus sources
  use it: `manual/man19`, `manual/man31`, `sources/basictests`,
  `sources/arcs`, `sources/diag6`) and, when it is reached, leaves a
  `skipped_directive` note.
- **`command "..."` raw text is not written by default** into the SVG/PNG/PDF
  output. rpic's SVG is structured — stable `s<N>` shape ids drive the GSAP
  animation layer, and PNG/PDF rasterize from that same tree — so an
  unvalidated snippet can corrupt every backend. A reached `command` leaves a
  note too.
- A skipped directive draws nothing and has no effect on the current
  position or direction. Geometry flows across it unchanged.
- For a source you trust, each directive is turned on by itself — see the
  amendment below. No binding turns them on.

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
| Circuit_macros examples from m4 | 111 | 87, nine of them only after a uniform rescale | 98, none rescaled (110 after the second round, below) |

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
- `print` takes strings, numbers and positions; a number is rounded to at
  most six decimals, trailing zeros dropped (`sprintf` keeps its own format).

Left as they are, on purpose or for later:

- The canvas grows to show text; dpic gives a string no width and lets it
  hang over the edge. Geometry is not affected.
- `arc up cw` (turn word after the direction word): dpic starts the arc away
  from the current position. rpic reads it as `arc cw up`.
- `print` above about 1e9: dpic's digits carry rounding noise.
- A negative `ht`/`wid` on a block: dpic keeps the sign (`B.n` ends up
  below `B.s`); rpic takes the magnitude.
- The arrowheads of an arc: dpic leaves them out of the page (those of a
  line are in it), so a head that reaches past the arc is cut. rpic keeps
  them on the page (`arcs.pic`, `basictests.pic`: the page is a head
  taller).
- A block declared smaller than what it holds (`[box wid 2 ht 2] wid 0.5`):
  dpic's page takes the declared size and cuts the drawing. rpic's page
  holds what is drawn.
- `.PS width`: dpic scales the geometry plus one `linethick` of margin,
  whatever each object's own `thick` and whether it is drawn. rpic measures
  what is painted, so a picture of thick or of invisible objects comes out
  a fraction of a percent off the requested width (0.4 % for
  `.PS 2; line invis right 3`).
- `man47.pic` draws with unseeded `rand()`.
- `Btree.m4`: dpic draws one line more. It comes from a test
  `Bot.len*Top.len*Move.len > 0` on three lengths that are zero but for
  rounding (1e-16 × 1e-17 × 0.8); rpic gets exactly zero and draws none.
  That is noise in dpic, not a rule to copy.

### The second round (#509, after 0.20.0)

Ten Circuit_macros examples stopped in the parser or the evaluator
(`Buttons`, `Consumption`, `EVplugs`, `Heathkit`, `Loglog`, `Mixer`,
`Plate`, `ex09`, `rotatetext`, `worm`) and others drew differently
(`Csource`, and `Plate` once it compiled). Agreement on the Circuit_macros examples went from 98 to 110 of
111 — `Btree` is the one left, see above; 115 of the examples compile, `csc`
with `--allow-sh`, since it runs awk and sed. The rules, each read from
`dpic -v`:

- The page is the box around everything placed, seen or not: an object
  drawn `invis` takes its room (`box invis wid 2 ht 2; circle at last box`
  is a 2 in page), and so does the size a block declares
  (`[ … ] wid 2 ht 2`). The `bbox` of an object in `--json` stays `null`
  for an outline that is not drawn and has no fill; a `move` keeps the box
  of its path.
- The box of an arc is exact: its ends and the points where it crosses an
  axis direction. rpic sampled thirteen points and a block holding an arc
  came out up to 1.5 % short (`arcs.pic`).
- `( sh "command" )` is an expression: what C's `system` returns, the exit
  status times 256 on Unix; −1 where the source is not trusted to run
  commands, as in dpic's safe mode, with the note a skipped `sh` leaves.
- For a source trusted to run commands, `copy "file"` of a file that is not
  there when the source is read waits until the statement is reached: a
  `sh` before it may write the file (dpictools' `copythru`). Not trusted,
  the missing file is the error it was.
  The file is read next to the file its `copy` is written in. It may draw
  and call macros; a macro it *defines* is seen by what is read after it
  (the body of a `for` or an `if`), not by the text that follows on the
  same level, which was read before the command ran.
- The text of a `sh` or `command` written in a macro body takes the
  macro's arguments (`sh "sed … $2 > tmp"`).
- In a string a backslash escapes the quote and nothing else: `"a\\"b"`
  is `a\"b`, the second backslash taking the quote.

- `f<A,B>` where a label takes its position: `C: 0.5<A,B>`, and in a sum.
- A parenthesised position gives a coordinate inside a pair:
  `((f between A and B).x, y)`.
- `.PS` and `.PE` are markers only where a statement can begin. After a
  name, `]` or `)` the dot is the member separator, so a label may be called
  `PE` (`J.PE.thick`).
- `.thick` gives the thickness an object was drawn with, in points: its
  `thick`, or `linethick` at the time; 0.8 for a negative one, which means
  the default. A block has none (dpic: "inapplicable"; rpic: 0).
- A line that begins with a backslash and a letter (`\sf`, `{\Huge` — the
  braces still open a group) is TeX, not pic, to its end: a `;` or a `~` in
  it means nothing. dpic copies the line to its output; rpic draws nothing
  for it. The same after a `;` on a pic line: in `box; \it x; circle` only
  the box is pic.
- Ordinals inside a block: `B. 2nd box`, `B.last []`, counted among the
  objects the block itself drew. A named position (`A: (2,3)`) is not an
  object for an ordinal, inside a block or outside: `1st ""` is the first
  string.
- `same` takes how the previous object of the kind was drawn, not only its
  size: colours, thickness, dashes, `invis`, the corner radius of a box and
  the arrowheads of a line or spline. It stands where it is written: what
  comes before it is replaced (`box thick 3 same` has the previous
  thickness; `line <- same` after `line ->` has its head at the end, and
  after a plain `line` has none), what comes after decides (`box same
  dashed` is drawn, dashed, even after an `invis` box; `line same <-`).
  An arc takes no heads from `same`.
  `arc same` with nothing else said is the previous arc itself, moved to
  start at the current position, and it leaves in the direction that one
  left in. With a radius, a sense or a direction of its own it is drawn
  anew, entered in the direction the previous one was entered in.
  (`spline same`: dpic's own output is broken there; rpic draws a spline
  over the previous one's end-to-end displacement, in its style — the
  points in between are not copied.)
- `arrow` and `line` are kinds of their own, for `same` and for ordinals:
  `last line` passes over an `arrow`, `last arrow` over a `line`, and a
  `line ->` is a line. Where an ordinal then has nothing to name — dpic
  stops with "Enumerated or previous object not found" — rpic counts the
  two together, as it did before (`arrow; print last line.len`). `same`
  has no such fallback: `line same` with no line before it is a default
  line (dpic stops there too).

### The third round: `examples/dpv` (2026-12-20)

Circuit_macros ships a second set of examples, `examples/dpv` — 136 files
`*DPV.m4` written for `dpic -v`, built as `m4 svg.m4 X.m4 | sed '/^%/d' |
dpic -v`. Dwight Aplevich tests rpic with it; it had never been in this
audit. With Circuit_macros 10.8, dpic compiles 130 of them (`Connectors`,
`csc`, `Incleps`, `Lgate`, `Loglog` and `Smithchart` stop in dpic too).
rpic 0.21.2 compiled 124; it now compiles the 130. Of the 126 compared
(ink, text left out, 4 px at 192 dpi), 0.21.2 agreed with dpic in 81 with
the same page and in 31 more with a page of another size. It now agrees
in 107 and 18 — measured with `--raw-output`, so that the `<g fill=…>`
that `command` writes takes effect as in dpic, and counting the three
whose only difference is dpic's grey names (below). The one left,
`randomDPV`, draws with unseeded `rand()`. The rules, each read from `dpic -v`:

- A comment may follow the string of `command "…"` (`command "</g>" #
  end`): rpic went on reading the raw text to the end of the file
  (`ArrowFnDPV`, `GrayCodeDPV`, `BtreeDPV`). And `\#` at the end of a line
  still continues it — the comment goes first (`CountingDPV`).
- The strings of a text object are all written at one x: the object's
  centre, moved by its last `ljust`/`rjust`, less or plus half its
  declared `wid` as the first string is `ljust` or `rjust`. A declared
  `wid` counts in the page, as dpic's does (`"height" wid 0.8 rjust at
  last line` in the manual's `man06.pic`, whose page is now dpic's).
- The last `from` written is the one that counts, and for an arc the last
  `to` (`arc to N ccw from A to B with .c at C` in `sfgDPV` ends at B).
- A bare length (`line 0.3`) is the length of the default move only. A
  direction word, a `to` or a `by` in the same segment replaces it:
  `line 0.3 left 0.5` goes 0.5 to the left and `line 0.3 left` goes
  `linewid` to the left (`AdderDPV`: `arrow e left d`). `line 0.3 then
  left 0.5` keeps both, each in its segment.
- `solid` and `invis` take no operand: `line invis 0.1` is a line of 0.1.
  `dashed` and `dotted` keep theirs (`MoreTableDPV`, where the elements
  drawn without leads had leads).
- The body of a `for` or of an `if` that defines or undefines a macro is
  read one statement at a time, each after the one before it has run, and
  again on every turn of a loop — dpic reads as it executes
  (`EmarrowsDPV`: `if i%2 then {define m4cw {cw}} else {define m4cw
  {ccw}}; arc m4cw to …`). A body that defines nothing is parsed once, as
  before. (What follows such a statement: see the rules that came with
  11.2, below.)
- With `--raw-output`, text that uses `xlink:href` (Circuit_macros'
  hyperlinks) gets the prefix declared on the root element; without it
  the SVG was not XML (`NportDPV`, `ResistorsDPV`, `quickDPV`).
- Time: the macro table is shared, not copied, each time a deferred body
  is parsed, and a parser is told only the variables that are extension
  words. `CrullerDPV` went from 96 s to 15 s and `DiniDPV` from 54 s to
  3 s (dpic: 5 s and 1 s); the rest was the copy of the variables each
  block made, gone since (below).

With Circuit_macros 11.2 (CTAN, 2026-12-20) the set has 146 files. dpic
compiles 142 of them as the table above builds them; `LgateDPV`,
`LT3724DPV`, `TimerDPV` and `xcsDPV` want more than that one m4 line. rpic
compiles the same 142, six of them with `--allow-sh` (`ColdControlDPV`,
`cscDPV`, `LoadflowDPV`, `LoglogDPV`, `SmithchartDPV`, `SocketsDPV` run
`sh` through `dpictools.pic`, and `InclepsDPV` writes a file). The ink
agrees in 115 with the same page and in 25 with another; `randomDPV` is
the one left. Two more rules came from it:

- `continue to A then to B` adds A once. rpic put it twice, which is a
  corner in a spline (`WindingsDPV`, whose windings are continued in a
  loop).
- `print "text" > "file"` writes the line to a file and `>>` appends
  (`InclepsDPV`). rpic does it for a source trusted to run commands
  (`--allow-sh`, `Trust::shell`) — dpic's safe mode refuses it as well —
  and otherwise leaves it undone with a note, so the picture still
  compiles. The file is written where `copy` and `sh` resolve.
- A justified text object placed by a corner (`"x" ljust with .w at P`) is
  not moved by its justification: it stands `textoffset` clear of P on
  each side the corner names (`.w` to the right of P, `.n` below it, `.ne`
  both), and its strings are set about its own centre line whatever
  `above` or `below` said. Placed by `at`, the justification moves it, as
  before. 168 combinations of justification, size and corner agree with
  dpic in the object's centre and in where the string is written.
- dpic reads as it runs, so what follows an `if` or a `for` whose body
  defines or undefines a macro sees the new macro (`for i=1 to 2 do {
  define w {up} }` then `line w`). rpic expands the file before it runs
  it; it now stops expanding at such a statement and reads the rest — up
  to the end of the enclosing block, then what follows that block — when
  the evaluator gets there. And a macro a block defines as it runs stays
  defined after the block, as macros are global.
- Time: a block no longer copies the table of variables of the scope it
  is written in; the table is layered and shared (`crate::vars`).
  `CrullerDPV` takes 1.9 s (dpic: 4.2 s; rpic 0.21.2: 96 s) and
  `DiniDPV` 0.5 s (dpic: 0.8 s); the 142 files together take 7 s.

Of the four that dpic does not compile from that one line: `xcsDPV.m4` is
a library of macros, not a picture; `LgateDPV` wants `liblog.m4` on the
line (`m4 svg.m4 liblog.m4 LgateDPV.m4`), and then its ink agrees;
`LT3724DPV` and `TimerDPV` come out of m4 wrong in this distribution
(`m4m4pincount` left in the text by line 201 of `icsDPV.m4`; "bad
expression in eval: 2*((E))" at `TimerDPV.m4:18`), with GNU m4 and with
rpic's m4 alike.

What still differs, and is not a rule to copy:

- dpic writes `fill 0.25`, `0.5` and `0.75` as the SVG names `darkgray`,
  `gray` and `lightgray`, which are (169,169,169), (128,128,128) and
  (211,211,211): its "dark" grey is lighter than its grey. rpic writes
  the grey asked for (`EEPDPV`, `EVplugsDPV`, `slddiagsDPV` show it).
- The 18 with a page of another size have the same ink: rpic makes room
  for a text by an estimate of its width where dpic counts nothing for a
  text with no declared `wid` (in `cbresistorDPV` it is dpic's page that
  is the wider one, by the label `100&#937;`).
## Follow-up Candidates

| Candidate | Priority | Notes |
| --- | --- | --- |
| Raw backend `command`/`sh` parity policy | Done | Policy decided in #129: skipped by default; opt-in for a trusted source since DECISIONS E5 (`--allow-sh`, `--raw-output`). Documented above. Since #481 each skipped directive that is reached leaves a note: the `notes` array of `--json` (absent when empty), a `note:` line on the CLI's stderr. Notes are not warnings, so the corpus stays warning-clean. |
| Style/CSS/gradients | High | Track in #116. Should not overload dpic `shaded` color strings unless the syntax is explicit and backend-stable. |
| TeX/LaTeX labels | Medium | Track in #115. Backend raw commands and TeX labels interact, but should remain separate from geometry parity. |
| Native `close` extension | Done | Implemented as a contextual `line` attribute inspired by Pikchr; documented in `docs/extensions.md`. |
| Native slanted box attributes | Low | Prefer macro/path idioms unless a small explicit extension is justified. |
