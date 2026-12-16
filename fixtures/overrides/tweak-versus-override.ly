\version "2.24.0"
% \tweak and \override on the same grob and property; \tweak is more specific.
{ \override NoteHead.color = #blue c4 \tweak color #red d4 e4 }
