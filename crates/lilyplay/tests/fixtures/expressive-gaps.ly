% SPDX-License-Identifier: MIT OR Apache-2.0
%
% Original material: the four shapes the design leaves exactly as written in the MIDI file — a glissando
% into a rest, into a skip, into a chord, and across a semitone. The semitone is the one of them
% playback still slides: its run is the written note tied to a marked copy of itself.

\version "2.24.0"

\score {
  \new Staff = "gaps" \relative c' {
    c1\glissando r1 |
    c1\glissando s1 |
    c1\glissando <e g>1 |
    c1\glissando cis1 |
  }
  \midi { }
}
