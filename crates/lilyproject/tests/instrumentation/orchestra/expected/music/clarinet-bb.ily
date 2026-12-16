\version "2.24.0"
\language "nederlands"

% Written pitch: a written c' sounds bes (\transposition bes).
clarinetBbOneMusic = \relative c'' {
  \clef treble
  \transpose bes c' \global
  R1
}

clarinetBbTwoMusic = \relative c'' {
  \clef treble
  \transpose bes c' \global
  R1
}

clarinetBbMusic = { \partCombine \clarinetBbOneMusic \clarinetBbTwoMusic }
