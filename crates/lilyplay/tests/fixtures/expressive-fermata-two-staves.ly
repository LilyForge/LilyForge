% SPDX-License-Identifier: MIT OR Apache-2.0
%
% Original material: a fermata carried by one staff of two. the claim is that no written
% duration changes, so the staff without the mark stays in step with the staff that has it.

\version "2.24.0"

\score {
  \new PianoStaff <<
    \new Staff = "up" \relative c'' { c4 d e f | g1\fermata | c,4 d e f | }
    \new Staff = "down" \relative c { c4 d e f | g1 | c,4 d e f | }
  >>
  \layout { }
  \midi { }
}
