\version "2.24.0"
% The same property set in \layout and overridden in the music: the raw material
% for `grobtrace`, which has to say which one won and why.
\score {
  { \override NoteHead.color = #blue c4 d e f }
  \layout { \context { \Voice \override NoteHead.color = #red } }
}
