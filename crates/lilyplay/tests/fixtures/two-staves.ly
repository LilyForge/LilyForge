% SPDX-License-Identifier: MIT OR Apache-2.0
%
% Original material written for LilyForge's tests. `two-staves.midi` beside it is LilyPond 2.26.0's
% output for this file, committed so the SMF reader's tests need no installation.

\version "2.24.0"
\score {
  \new StaffGroup <<
    \new Staff = "fl" \with { midiInstrument = "flute" } \relative c'' { \tempo 4 = 90 c4 \grace d8 c4 e8 f g4 | \repeat volta 2 { a b } \alternative { { c2 } { d2 } } \tempo 4 = 120 e1 }
    \new Staff = "vc" \with { midiInstrument = "cello" } { \clef bass << { c2 d } \\ { e,2 f, } >> \tuplet 3/2 { g4 a b } c'4 r1 }
  >>
  \layout {}
  \midi {}
}
