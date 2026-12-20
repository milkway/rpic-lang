# Circuits with rpic

rpic ships a native circuit-element library (the `-c` flag, or `copy "circuits"` as the
first line INSIDE the picture (after `.PS` when the source has one: nothing above `.PS` is read) — the in-source spelling, works everywhere including the
browser). It is the circuit_macros vocabulary (Aplevich) drawn natively: two-terminal
elements take two points and draw the wiring, multi-terminal devices take a centre.

Render: `rpic -c --svg fig.pic`. Studio: https://studio.rpic.dev detects the library
from the source.

## Labels are LaTeX, always

Every label of a schematic is written as TeX math, between dollars, and the figure
says `texlabels = 1` (or is rendered with `-t`): part names (`"$R_1$"`), values with
their units (`"$4.7\,\mathrm{k}\Omega$"`, `"$100\,\mathrm{nF}$"`), node and signal
names (`"$v_o$"`, `"$V_{CC}$"`), and **the polarity signs, `"$+$"` and `"$-$"`** — a
typed `-` is a hyphen, shorter and lower than the minus that pairs with a plus. One
backslash per command in the pic source. Look at the PNG: a label that shows its
dollars means `texlabels = 1` is missing.

## Two-terminal elements — `element(P, Q)`

`resistor capacitor inductor diode led zener schottky battery fuse switch spdt
pushbutton lamp meter voltmeter ammeter ohmmeter crystal speaker antenna motor
generator bell thermistor varistor ldr potentiometer polcap varcap varind
voltage_source current_source ac_source vsource_ctrl isource_ctrl isource tline bus
wire hop` — each draws from P to Q, the symbol centred, the leads filling the rest.
Three take other arguments: `spdt(Common, Closed, Open)`, `meter(P, Q, "V")` (the
letter in the circle) and `antenna(P)`.

```pic -c
texlabels = 1
A: (0,0); B: (1.4,0); C: (2.8,0); D: (2.8,-1.2); E: (0,-1.2)
resistor(A, B);      "$R_1$" above at (0.5 between A and B) + (0, 0.26)
capacitor(B, C);     "$C_1$" above at (0.5 between B and C) + (0, 0.26)
wire(C, D)
battery(D, E);       "$V_1$" below at (0.5 between D and E) + (0, -0.3)
"$+$" above at (0.5 between D and E) + (0.2, 0.05)     # the long plate, toward the first point
"$-$" above at (0.5 between D and E) + (-0.2, 0.05)
wire(E, A)
dot at B
ground(E)
```

Rules that keep a schematic readable:

- Lay the circuit on a **0.5 in grid**: nodes at multiples of 0.5, elements 1.0–1.5 in long.
- Label every element once, offset 0.18–0.22 in from the lead, never on the symbol.
- `dot at P` marks a junction; a wire crossing without a dot is no connection.
- `ground(P)` hangs the ground symbol below P; `terminal(P)` draws an open terminal.
- The default stroke is right for print; use `thick` only for a highlighted path.

## Multi-terminal devices — `device(Center)`

Transistors `npn pnp nmos pmos njfet pjfet phototransistor`, `opamp`, gates
`and_gate or_gate nand_gate nor_gate xor_gate xnor_gate not_gate buffer` (+ IEEE
`ieee_and ieee_or ieee_xor ieee_buf`, `iecgate`), `transformer relay mux ic_block`.
Three of these take other arguments: `relay(P, Q)` (the coil, between two points),
`iecgate(Center, "label")` and `ic_block(Center, "name")`.
The others export their pins as **variables** after the call: `gBase_x/gBase_y gColl_* gEmit_*`
(BJT), `gGate_* gDrain_* gSrc_*` (FET), `gA_* gB_* gY_*` (gates; `gA`/`gY` for `not_gate`
and `buffer`), `gIm_* gIp_* gY_*` (opamp: inverting, non-inverting, output), `gP1_* gP2_*
gS1_* gS2_*` (transformer), `gW_*` (potentiometer wiper). Wire from them:

```pic -c
margin = 0.1
texlabels = 1
Q1: npn((0,0))
line left 0.4 from (gBase_x, gBase_y); B: last line.end; "$B$" above at B + (0, 0.08)
line up 0.4 from (gColl_x, gColl_y);   "$C$" above at last line.end
line down 0.4 from (gEmit_x, gEmit_y); ground(last line.end)
Bin: B - (1.2, 0)                       # name the far end: macro arguments are places, not expressions
resistor(B, Bin); "$R_b$" above at (0.5 between B and Bin) + (0, 0.18)
```

For pins as **labels** (`Q1.B`, `Q1.C`) wrap the device in a block (`Q1: [ npn(...); B: ...; C: ... ]`).

## Circuit_macros sources (m4)

The `-c` library is the short road. When the user has, or asks for, a **Circuit_macros**
source (Aplevich's m4 macros: `resistor(right_ elen_); llabel(,R_1,)`, `cct_init`), rpic
draws it as written — it carries its own m4 (rm4, GNU m4 compatible), no other program:

```sh
rpic -I "$CM" svg.m4 fig.m4 -o fig.svg        # a source named *.m4 is expanded first
rpic --m4 -I "$CM" svg.m4 - < fig.m4 --png -o fig.png
rpic --m4-expand -I "$CM" svg.m4 fig.m4       # the pic text m4 produced, to debug
```

- `$CM` is the Circuit_macros directory: a full TeX Live has it at
  `texmf-dist/doc/latex/circuit-macros` (TinyTeX and other slim installs leave it out);
  otherwise download it from https://ctan.org/pkg/circuit-macros. `svg.m4` is its
  configuration for an SVG processor and goes first; every file before the last is read
  as a library.
- No `-c` for an m4 source: the elements come from Circuit_macros. `-t` still typesets
  its `$…$` labels.
- m4 expands a macro name wherever it stands outside a `#` comment — **inside a pic
  string too**, with no error: `"the resistor here"` comes out as pic code. Quote such a
  word m4's way, `` "the `resistor' here" ``, and LOOK at the render.
- pic errors carry the line of the expanded text, not of the `.m4` file.

Docs: https://rpic.dev/docs/circuit-macros.

## Composition patterns

- **Series chain**: name the nodes first (`A: (0,0); B: A + (1.5,0); …`), then elements
  between them; the wiring follows for free.
- **Parallel branch**: two nodes, several elements between offset points joined by `wire`.
- **Loops/arrays**: `for i = 0 to 3 do { resistor((i*1.5, 0), (i*1.5 + 1.5, 0)) }`.
- **Value labels**: `"$R_1 = 4.7\,\mathrm{k}\Omega$"`, or the value on a second line under
  the name.
- **Highlighting**: one `thick 1.6 outlined accent` path (a current loop, the feedback
  path), everything else default — same focal rule as the diagrams.

## Simulation (Studio)

A figure marked `spice = 1` that uses the dune prelude's elements (`vsource`, `isource`,
`acsource`, plus the `-c` names) gets a **Simulate** tab in the Studio: `.tran`, `.ac`,
`.dc` cards as troff lines (`.tran 1u 10m` in column 1), sliders on element values,
probes on nets, `.measure` results. The deck is extracted from the drawing: a wire
touching a lead is a connection, so draw honest topology.

- **Name the nodes you will read, not the ground.** A labelled place becomes the net's
  name (`Out` → `v(out)`); the ground net is always `0`, so a label on it only earns a
  `node-name-conflict` warning. Give ground plain coordinates and a `ground(...)`.
- **Sources**: a scalar value (`DC 5`, or `AC 1` under `.ac`) gets a slider; a waveform
  (`PULSE(…)`, `SIN(…)`, `EXP(…)`, `SFFM(…)`, `PWL(…)`) opens an editor with one field
  per argument written in the source — so spell out the arguments you want to tune.
- **Working examples**: the Studio's Examples menu, under the *Simulation* tag (RC step
  with `.measure`, RLC `.ac`, rectifier with `.four`, BJT amplifier, CMOS inverter, a
  tolerance run with a seed, and Circuit_macros figures in m4).
- **A Circuit_macros figure simulates too**: `include(libspice.m4)` and wrap each element
  with its SPICE name and value — ``spice_elem(R1, 1k, `resistor(right_ elen_)')`` — the
  Studio and `dune pic --m4` serve that file. The simulator is dune
  (https://milkway.github.io/dune/): netlists, cards and expressions are documented there.

```pic skip
spice = 1
texlabels = 1
.tran 10u 5m
In: (0,0); Out: (1.5,0)
V1: vsource(In, (0,-1.2), SIN(0 1 1k), "$v_i$")
R1: resistor(In, Out, 1k, "$R_1 = 1\,\mathrm{k}\Omega$")
C1: capacitor(Out, (1.5,-1.2), 1u, "$C_1 = 1\,\mu\mathrm{F}$")
line from V1.N to C1.N
ground((0.75,-1.2))
```
