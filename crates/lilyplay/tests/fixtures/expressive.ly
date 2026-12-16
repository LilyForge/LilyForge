% SPDX-License-Identifier: MIT OR Apache-2.0
%
% Original material for LilyForge's expressive-MIDI tests: one of each mark the
% interpretation is claimed to perform, in a named staff so following can tell it apart.
%
% Bar 1: a staccato quarter — LilyPond performs this one unaided — then a slur.
% Bar 2: a trill, a trill spanner, and a tremolo written `c4:16`.
% Bar 3: a glissando across a minor sixth.
% Bar 4: a fermata on a whole note, which slows the beat for exactly that note.

\version "2.24.0"

\score {
  \new Staff = "solo" \relative c' {
    \tempo 4 = 60
    c4-. d4( e4 f4) |
    g4\trill a4\startTrillSpan b4\stopTrillSpan c4:16 |
    c4\glissando aes'4 r2 |
    g1\fermata |
  }
  \layout { }
  \midi { }
}
