\version "2.24.0"
\language "nederlands"

oboeOneMusic = \relative c'' {
  \clef treble
  \global
  R1
}

oboeTwoMusic = \relative c'' {
  \clef treble
  \global
  R1
}

oboeMusic = { \partCombine \oboeOneMusic \oboeTwoMusic }
