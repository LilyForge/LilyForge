\version "2.24.0"
\language "nederlands"

bassoonOneMusic = \relative c {
  \clef bass
  \global
  R1
}

bassoonTwoMusic = \relative c {
  \clef bass
  \global
  R1
}

bassoonMusic = { \partCombine \bassoonOneMusic \bassoonTwoMusic }
