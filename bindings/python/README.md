# rpiclang (Python)

Python bindings for [rpic](https://github.com/milkway/rpic-lang) — the pic
graphics language rendered to SVG / PNG / PDF, with animation manifests.

rpic is a Rust reimplementation of **Brian W. Kernighan**'s pic language. Its
grammar and behaviour follow [**dpic**](https://gitlab.com/aplevich/dpic) by
**J. D. (Dwight) Aplevich**, the reference implementation of pic, and its
circuit library is modelled on his
[**circuit_macros**](https://gitlab.com/aplevich/circuit_macros).

> An independent project, not affiliated with, maintained by or endorsed by
> the authors of pic, dpic, circuit_macros or pikchr.

```sh
pip install rpiclang        # distribution name; you `import rpic`
```

```python
import rpic

svg = rpic.render_svg('box "hi"; arrow; circle "x"')
open("out.png", "wb").write(rpic.render_png("box \"hi\"", scale=2.0))
open("out.pdf", "wb").write(rpic.render_pdf("box \"hi\""))

# circuit library (or write `copy "circuits"` in the source itself):
svg = rpic.render_svg('A:(0,0); B:(2,0)\nresistor(A,B)', circuits=True)

# TeX math labels, exactly like `rpic -t`:
svg = rpic.render_svg('box "$-\\frac{T}{2}$" fit', texlabels=True)

# the parsed bundle: svg + animation manifest + diagnostics + warnings
bundle = rpic.compile('box\nanimate last box with "pop"')
bundle["animations"]   # [{"id": "s0", "effect": "pop", ...}]
bundle["diagnostics"]  # lines emitted by pic `print`
bundle["warnings"]     # structured warnings (ignored attributes, ...)
bundle["objects"]      # per-object geometry: {"id": "s0", "kind": "box",
                       #   "bbox": {x,y,w,h} | None, "line", "col", ...}
                       #   + "link" when `link "<url>"` set one
# only when the source uses them (same keys as `rpic --json`):
#   "interactions" ([{"id", "kind": "drag", "inertia"?, "bounds"?, "axis"?}]
#   for `draggable`), "places", "passthrough", "scroll"
# (compile_json returns the same as a JSON string)

# the scene: the resolved draw list as device-independent JSON
# (inches, y-up, cubic curves, descriptor style — see docs/scene.md)
# maps: the drawing georeferenced (docs/geopic.md)
src = 'geo_lon = -34.88\ngeo_lat = -8.05\ngeo_scale = 400\nB: box "hub"'
fc  = rpic.geo.to_geojson(src)
out = rpic.geo.compile(src, anchor=(-34.88, -8.05), frame="mercator")  # geojson, warnings, registration
gdf = rpic.geo.to_geodataframe(src)      # pip install "rpiclang[geo]"

scene = rpic.scene('geo_lon = -34.88\nB: box "hub"\narrow right from B.e')
scene["vars"]["geo_lon"]      # -34.88 — every variable's final value
scene["items"][1]["kind"]     # "arrow", in draw order, ids matching the SVG
scene = rpic.scene(src, flatten=1e-3)   # curves as polylines
bundle = rpic.compile(src, scene=True)  # or riding the bundle ("scene" key)

# `copy "file"` includes resolve relative to `base`:
svg = rpic.render_svg('copy "shim.pic"\nbox', base="path/to/dir")

# compiling untrusted source? fence or disable filesystem includes
# ("sandboxed" = only files inside `base`, plus m4's own `include` dirs; "deny" = none at all;
#  the embedded `copy "circuits"` library always works):
svg = rpic.render_svg(user_source, base="jobs/42", include_policy="sandboxed")

# you can also cap evaluator work for pasted/shared documents:
svg = rpic.render_svg(user_source, max_loop_iterations=10_000, max_shapes=50_000)

# m4 sources (Circuit_macros): expanded by a built-in m4 before pic
svg = rpic.render_svg(open("circuit.m4").read(),
                      m4={"include": [circuit_macros_dir], "inputs": ["svg.m4"]})
```

`m4=True` is plain m4; the dict takes `include` (directories), `inputs`
(files read before the source), `define`, `files` (name → text, for when
there is no file system), `call_limit` and `name`. The built-in m4 reads
files under `include_policy` (its `include` directories stay readable when
sandboxed) and runs no commands. An m4 failure is a `CompileError` of kind
`"m4"`; its warnings are in `compile(...)["warnings"]`.

Compile errors raise `rpic.CompileError` (a `ValueError` subclass, so old
`except ValueError` code keeps working). `str(exc)` is the readable message;
`exc.info` is the structured diagnostic for editors:

```python
try:
    rpic.render_svg("bxo", circuits=True)
except rpic.CompileError as exc:
    exc.info  # {"message": ..., "line": 1, "col": 1, "end_col": 4,
              #  "file": None, "kind": "expected_token", "found": "`bxo`",
              #  "expected": "an object", "hint": "did you mean `box`?"}
```

Positions are always relative to **your** source — with `circuits=True` an
error on your line 1 reports line 1, and a problem inside a `copy` include
names it in `info["file"]` (`None` means your own input). With `m4=`, pic
positions refer to the expanded text; m4's own errors name the m4 source.

`compile()` also returns `notes` when something was skipped (a reached
`sh`/`command`, text outside `.PS` … `.PE`): separate from `warnings`.

## Test

```sh
maturin develop --release && pytest tests -q
```

## Build

```sh
pip install maturin
cd bindings/python
maturin develop --release     # installs into the current environment
# or: maturin build --release  → wheels in target/wheels/
```

## Philosophy

rpic follows the Unix way of building software, as Brian Kernighan tells it
in *UNIX: A History and a Memoir*: one program for one job, output that
another program can read, plain text as the format. This package is an
interface to the one rpic engine and adds nothing to the language: the same
source gives the same picture here, on the command line and in every other
binding. More at [rpic.dev/docs/philosophy](https://rpic.dev/docs/philosophy/).
