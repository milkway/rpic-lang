.PS
include(libcct.m4)include(labels.m4)
cct_init
linethick=linethick*(1.5)
In:circle radius .05
line right_ dimen_/4;
R1:resistor(right_ dimen_);llabel(,R,)
L1:line right_ dimen_/2
R2:resistor(right_ dimen_);llabel(,R,)
L2:line right_ dimen_/2
L3:line right_ dimen_/2
Amp:opamp(right_ elen_,"$+$","$-$",.6,) with .In1 at L3.e
line from L1.c up_ dimen_ then right_ dimen_*1.5
C1: capacitor(right_ dimen_); llabel(,C,)
L5:line right_ dimen_*1.5
L7:line down_ (Here.y - Amp.Out.y)
move to L2.c;
C2: capacitor(down_ dimen_); rlabel(,C,); ground(,T);
line from Amp.Out right_ dimen_;
circle radius .05
line from Amp.In2 left_ dimen_/4 then down_ dimen_*.75
L8:line right_ (L7.e.x - Here.x)
resistor(up_ dimen_); llabel(,R_2,); line up_ (L7.e.y - Here.y);
move to L8.e
resistor(down_ dimen_); rlabel(,R_1,); ground;
.PE
