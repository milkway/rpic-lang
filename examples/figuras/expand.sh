#!/bin/sh
# Regenerate figNN.pic from figNN.m4 with rpic's built-in m4 and
# Circuit_macros (not shipped here: it comes with TeX Live, or from CTAN).
#
#   ./expand.sh [path/to/circuit-macros]
#
# The expansion is committed so that the figures render, and the corpus test
# runs, on a machine without Circuit_macros.
set -eu
cd "$(dirname "$0")"
CM=${1:-${CIRCUIT_MACROS:-$(kpsewhich --var-value=TEXMFDIST)/doc/latex/circuit-macros}}
RPIC=${RPIC_BIN:-rpic}
# Without the library every figure would expand to an error message.
[ -f "$CM/libcct.m4" ] || { echo "expand.sh: no Circuit_macros in '$CM'" >&2; exit 1; }
for src in fig[0-9]*.m4; do
  out=${src%.m4}.pic
  {
    echo "# Generated from $src by expand.sh (Circuit_macros 10.8 under svg.m4)."
    echo "# Edit the .m4, not this file."
    # The library records where it was read from; keep the path out.
    "$RPIC" --m4-expand -I "$CM" svg.m4 "$src" | sed "s#\"$CM/dpictools.pic\"#\"dpictools.pic\"#"
  } > "$out"
  "$RPIC" -c --svg "$out" -o "${src%.m4}.svg"
done
