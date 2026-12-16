\version "2.24.0"
\language "nederlands"

% Written pitch: a written c' sounds bes (\transposition bes).
trumpetBbOneMusic = \relative c'' {
  \clef treble
  \transpose bes c' \global
  R1
}

trumpetBbTwoMusic = \relative c'' {
  \clef treble
  \transpose bes c' \global
  R1
}

trumpetBbMusic = { \partCombine \trumpetBbOneMusic \trumpetBbTwoMusic }
