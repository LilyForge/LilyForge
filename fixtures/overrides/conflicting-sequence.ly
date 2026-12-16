\version "2.24.0"
% Two overrides of one property in sequence: the second wins, the first is on
% the stack beneath it, and \revert exposes that.
{
  \override NoteHead.font-size = #2 c4
  \override NoteHead.font-size = #5 d4
  \revert NoteHead.font-size e4
}
