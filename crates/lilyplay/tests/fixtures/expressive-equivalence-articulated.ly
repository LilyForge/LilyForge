% SPDX-License-Identifier: MIT OR Apache-2.0
%
% The hand-written twin of `expressive-equivalence.ly`: the same music, `\articulate` applied by the
% author, and a `\midi` alone. Its MIDI is what the score split must reproduce exactly.

\version "2.24.0"

\include "articulate.ly"

music = \relative c' {
  \repeat volta 2 { c4-. d4( e4 f4) | }
  g4\trill a4:16 b2\prall |
  \grace d8 c4 \appoggiatura e8 d2. |
}

\score { \articulate \music \midi { } }
