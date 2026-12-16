% SPDX-License-Identifier: MIT OR Apache-2.0
%
% Original material for LilyForge's score-following tests: named staves, a grace note, a quintuplet
% whose ticks round, a chord, a tie and a transposing instrument.

\version "2.24.0"

\score {
  <<
    \new Staff = "fl" \with { midiInstrument = "flute" } \relative c'' {
      c4 \grace d8 c4 \tuplet 5/4 { e16 f g a b } <c e>4 ~ |
      q2 g2 |
    }
    \new Staff = "cl" \with { midiInstrument = "clarinet" \transposition bes } \relative c'' {
      d2 e4 f | g1 |
    }
  >>
  \layout { }
  \midi { }
}
