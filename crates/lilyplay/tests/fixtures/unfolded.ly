% SPDX-License-Identifier: MIT OR Apache-2.0
%
% Original material: a volta repeat unfolded for MIDI, so one written note sounds twice.

\version "2.24.0"

music = \relative c' { \repeat volta 2 { c4 d e f } g1 }

\score { \new Staff = "melody" \music \layout { } }
\score { \new Staff = "melody" \unfoldRepeats \music \midi { } }
