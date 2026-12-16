\version "2.24.0"
\language "nederlands"

fluteOneMusic = \relative c'' {
  \clef treble
  \global
  R1
}

fluteTwoMusic = \relative c'' {
  \clef treble
  \global
  R1
}

fluteMusic = { \partCombine \fluteOneMusic \fluteTwoMusic }
