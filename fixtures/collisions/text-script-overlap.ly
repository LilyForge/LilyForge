\version "2.24.0"
% Long text scripts on adjacent notes, with padding removed so they overlap.
{
  \override TextScript.padding = #-1
  \override TextScript.outside-staff-priority = ##f
  c4^"a very long marking indeed" d4^"another very long marking"
}
