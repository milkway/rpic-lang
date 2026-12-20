# rpic — diagrams as text, for Claude

A skill that teaches Claude to draw with [rpic](https://rpic.dev), a Rust implementation of
Kernighan's *pic* picture language. Ask for an architecture, flow, sequence, state or
timeline diagram, a circuit schematic, or a sketch placed on a map; Claude writes a short
`.pic` source, renders it, looks at the picture, fixes what is wrong, and hands you the
source with its SVG, PNG or PDF (or GeoJSON for a map).

The source is the deliverable: it is plain text, it diffs, and the same command draws it
again next year.

## What it contains

- `SKILL.md` — the method: decide the kind of picture, write, render, look, fix, deliver.
- `references/` — one page per family (diagrams, circuits, maps), the language notes, the
  two editorial themes printed in full, and how to render and check a figure.
- `evals/` — three tasks with graders, for `claude plugin eval`.

## What it needs and what it does on your machine

The skill has no hooks, no MCP server and no network access of its own. It asks Claude to
run the `rpic` command line program, which you install yourself: the Homebrew formula
`rpic` of the tap `milkway/rpic`, the Scoop manifest of the rpic-lang repository, a `.deb`,
the crate `rpic-cli` on crates.io, or a static binary from the releases page of
`milkway/rpic-lang` on GitHub — each with its steps on
[the installation page](https://rpic.dev/docs/installation/). The skill installs nothing. rpic reads the source you
give it and writes the picture; it sends nothing anywhere. Circuit_macros sources (m4) are
expanded by rpic's built-in m4, which reads files and runs no commands.

## Install

In Claude Code: `/plugin marketplace add milkway/rpic-lang`, then `/plugin install rpic@milkway`.

## Credits and licence

pic is Brian W. Kernighan's; dpic and Circuit_macros are Dwight Aplevich's; pikchr is
D. Richard Hipp's. rpic and this skill are by André Leite, under the BSD 2-Clause licence.
