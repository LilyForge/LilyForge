% SPDX-License-Identifier: MIT OR Apache-2.0
%
% Original material: music carrying only marks `articulate.ly` itself performs, so that the MIDI the
% score split produces can be compared byte for byte with the MIDI of the same music written by hand
% as `\score { \articulate … \midi { } }`. The split must add nothing of its own.

\version "2.24.0"

music = \relative c' {
  \repeat volta 2 { c4-. d4( e4 f4) | }
  g4\trill a4:16 b2\prall |
  \grace d8 c4 \appoggiatura e8 d2. |
}

\score { \music \layout { } \midi { } }
