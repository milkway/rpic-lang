divert(-1)
`
  labels.m4: element labels in math mode, for SVG.

  Circuit_macros typesets the arguments of the element label macros
  (llabel, rlabel, clabel, dlabel) in math mode when the output goes to
  LaTeX; under svg.m4 they are plain text.  These figures were written for
  LaTeX, so this file puts each such argument between dollars, and
  rpic typesets it.  An argument that is already a string or a sprintf is
  left as it is.  The last line turns rpic's TeX labels on for the figure;
  to dpic it is an ordinary assignment.

  A figure reads this file right after libcct.m4.
'
define(`fig_math',`ifelse(`$1',,,index(`$1',"),0,`$1',index(`$1',sprintf),0,`$1',`$`$1'$')')
define(`fig_m4label',defn(`m4label'))
define(`m4label',`fig_m4label(fig_math(`$1'),fig_math(`$2'),fig_math(`$3'),`$4',`$5',`$6',`$7')')
define(`fig_dlabel',defn(`dlabel'))
define(`dlabel',`fig_dlabel(`$1',`$2',fig_math(`$3'),fig_math(`$4'),fig_math(`$5'),`$6')')
divert(0)dnl
texlabels = 1
