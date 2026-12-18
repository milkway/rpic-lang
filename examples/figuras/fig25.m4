.PS
include(libcct.m4)include(labels.m4)
cct_init
topmargin = 0.04; bottommargin = 0.14   # the rail labels ($V_{cc}$ above, $V_{ss}$ below) overhang the page
linethick=linethick*(1.5)
Q1:bi_tr(down_,R,P) with .B at Here
L1:line from Q1.E up_ 1.5*dimen_
Q2:bi_tr(up_) with .E at Here
move from Q2.B left_ 1.5*dimen_
L2:line from Q1.C down_ dimen_/4
L3:line from Q2.C up_ dimen_/4
L5:line from Q2.B left_ dimen_/4
L6:line from Q1.B left_ dimen_/4
L7:line from L5.end to L6.end
line "$V_{ss}$" below from L2.end - (dimen_/2,0) to L2.end + (dimen_/2,0)
A:line "$V_{cc}$" above from L3.end - (dimen_/2,0) to L3.end + (dimen_/2,0)
line from L1.c right_ dimen_/2; down_;dot; llabel(,V_{sa},)
line from L7.c left_ dimen_/4; up_; dot; llabel(,V_{en},)
line invis from A.start + (0,dimen_/4) to A.end + (0,dimen_/4)
.PE
