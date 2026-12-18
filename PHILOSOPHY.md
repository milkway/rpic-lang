# Philosophy

rpic is written the way the Unix tools it descends from were written. pic
came out of Bell Labs' Computing Science Research Center, where Brian
Kernighan made it in the early 1980s, and the ideas of that room are the
ones we work by. They are set down in his *UNIX: A History and a Memoir*
(2019), chapter 9, around four maxims that Doug McIlroy published in the
*Bell System Technical Journal* in 1978. In short:

1. Make each program do one thing well. For a new job, build a new program.
2. Expect the output of a program to become the input of another, not yet
   known. Do not clutter the output. Do not insist on interactive input.
3. Build to be tried early. Throw away the clumsy parts and rebuild them.
4. Use tools to lighten the work, even if you must stop to build the tool.

Kernighan adds that these are "maxims to program by, though not always
observed". The same holds here. What follows is how each one shapes rpic,
and where we fall short of it.

## One thing: pic in, a picture out

rpic turns a pic description into a drawing. It does not typeset documents,
run macros of other languages or simulate circuits. Those are other jobs,
and other programs do them:

| Job | Program |
|-----|---------|
| expand m4 macros (Circuit_macros) | [rm4](https://github.com/milkway/rm4) |
| draw pic | **rpic** |
| put a drawing on the Earth as GeoJSON | `geopic-core`, a separate crate that reads rpic's scene |
| simulate the circuit a figure draws | [dune](https://github.com/milkway/dune) |
| edit in the browser | [rpic studio](https://studio.rpic.dev) |

Inside rpic there is one engine, `rpic-core`. The command line and the
Python, R, JavaScript and C packages are interfaces to it: none of them
draws anything by itself, so the same source gives the same picture
everywhere.

## Output that another program can read

`rpic` is a filter. It reads a file or standard input and writes the
picture to standard output, so the pipeline dpic users know still works:

```sh
m4 -I "$CM" svg.m4 fig.m4 | rpic --svg > fig.svg
```

- Messages go to standard error as `file:line:col: message`, and a failure
  is a non-zero exit status. Standard output holds the picture and nothing
  else.
- rpic never asks a question. Everything it needs is in the source and on
  the command line.
- For programs that want the drawing and not its image, there is data:
  `--json` (objects, places, warnings with positions), `--scene` (the
  resolved draw list, in inches) and `--geojson`. Each is documented and
  versioned, because we do not know who will read it. The GeoJSON output
  is such a reader: a separate crate that takes the scene as JSON.

## Plain text is the format

A picture is a text file. It can be read without rpic, compared with `diff`,
searched with `grep`, kept in version control and written by any program
that can print. There is no project file and no binary format. Kernighan
calls the pervasive use of text "a great simplification"; a drawing that is
text inherits every tool that works on text.

## A little language

pic is one of the specialized languages Unix is known for, next to regular
expressions, `make`, `eqn` and the shell. The idea, in Kernighan's words on
`make`, is to "create a notation or specification that declares what has to
be done, and write a program to interpret" it. You say what the picture is:

```pic
box "source"; arrow; ellipse "picture"
```

and the language places it. What rpic adds follows the same rule. An
extension is a word that reads the way one would say it aloud (`fit`,
`behind`, `dashed`, `animate A with "fade"`), and an animation is a
declaration that compiles to a timeline in JSON, not a script.

## Programs that write programs

The usual pic source is not typed by hand. m4 writes it from
Circuit_macros; a macro writes it from its arguments; an R or Python
program writes it from data. rpic is built to sit in the middle of such a
chain: macros and `copy` in the language, a built-in m4, named preludes,
and errors that name the file and the line a macro or an included file
came from.

## Try early, throw away

Releases are small and frequent, and every one is used at once by the R
package, the simulator and the Studio. When a better way appears, the
clumsy part goes. The largest example: for months rpic drew Circuit_macros
figures through a hand-written imitation of the library. When rpic could
run m4 itself, the imitation and every figure written over it were deleted
and the original sources took their place.

## Tools before effort

We do not decide by argument how pic should behave. dpic, Dwight Aplevich's
implementation, is the reference, and scripts compare rpic's geometry with
`dpic -v` over the dpic examples and the Circuit_macros examples. Other
tools hold the ground already won:

- every committed figure is rendered again on each test run and must come
  out the same, byte for byte;
- every example in the documentation is compiled by the real program when
  the site is built, so a broken example breaks the build;
- a change that claims to alter nothing is proved by rendering the whole
  corpus with the old and the new program.

## Use what you build

"We were all users of our own software, and that gave us a real incentive
to improve it", Kernighan writes of the document tools. rpic's logo is a
pic file, and the figures of this documentation and the diagrams of dune
are drawn with rpic. That is how many of its defects came to light.

## A program that has users is hard to change

Kernighan notes, about the tab in makefiles, that a good program attracts
users and then cannot change in any incompatible way. Two rules follow:

- **Classic pic means what it always meant.** Where rpic differs from dpic
  on a classic construct, that is a defect in rpic, and the fix is recorded
  in the changelog as a change that may move an existing drawing.
- **An extension costs nothing to those who do not use it.** Each is opt-in,
  and a source that does not use it produces the same bytes as before.

## Where we fall short

Kernighan's example of a tool that lost its way is `cat`, which copies bytes
and now has twelve options. rpic has more than twelve. It animates, embeds
fonts, typesets TeX and carries a library of circuit elements, and its
command line shows it.

We hold the line in three places. The language stays small: additions are
words, opt-in and inert. What can live outside does: m4, maps and
simulation are separate programs or crates. And the one job is never bent:
whatever is added, the same source still gives the same picture.

## Sources

- Brian W. Kernighan, *UNIX: A History and a Memoir*, Kindle Direct
  Publishing, 2019. Chapter 9, "Legacy", for the maxims and the themes
  above; chapter 5 for pic, `make` and the little languages.
- M. D. McIlroy, E. N. Pinson and B. A. Tague, "UNIX Time-Sharing System:
  Foreword", *The Bell System Technical Journal* 57(6), 1978.
- Brian W. Kernighan, "PIC — A Language for Typesetting Graphics",
  *Software — Practice and Experience* 12(1), 1982.

See also [ACKNOWLEDGMENTS.md](ACKNOWLEDGMENTS.md).
