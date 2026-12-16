\version "2.24.0"
% Nesting: a tuplet inside a repeat inside simultaneous music.
<<
  { \repeat unfold 2 { \tuplet 3/2 { c8( d e) } } }
  { \repeat unfold 2 { g4 g } }
>>
