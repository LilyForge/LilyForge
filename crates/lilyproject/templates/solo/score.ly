\version "2.24.0"

\header {
  title = "{{title}}"
  composer = "{{composer}}"
  instrument = "{{instrument}}"
  tagline = ##f
}

melody = \relative c' {
  \clef treble
  \time 4/4
  c4 d e f |
  g4 a b c |
}

\score {
  \new Staff \melody
  \layout { }
}
