\version "2.24.0"
% Two voices whose note heads occupy the same position without \voiceOne shifting them.
<<
  { \override NoteColumn.force-hshift = #0 c'4 d e f }
  \\
  { \override NoteColumn.force-hshift = #0 c'4 d e f }
>>
