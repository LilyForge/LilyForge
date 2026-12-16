% SPDX-License-Identifier: MIT OR Apache-2.0
%
% Original material: one of each fermata the design names, each on its own whole note or whole-bar rest,
% with an unmarked bar between them so the beat is restored and set again where a reader can see
% both. A multi-measure rest carries its marks as `MultiMeasureArticulationEvent`s rather than
% `ArticulationEvent`s, which is why bar 2 is here.

\version "2.24.0"

\score {
  \new Staff = "marks" \relative c' {
    \tempo 4 = 60
    c1 | R1\fermata |
    c1 | r1\fermata |
    c1 | c1\shortfermata |
    c1 | c1\longfermata |
    c1 | c1\verylongfermata |
    c1 | c1\henzeshortfermata |
    c1 | c1\henzelongfermata |
    c1 | c1\veryshortfermata |
    c1 |
  }
  \midi { }
}
