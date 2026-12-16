\version "2.24.0"

\header {
  title = "{{title}}"
  subtitle = "Violin II"
  composer = "{{composer}}"
  tagline = ##f
}

\include "../lib/music.ily"

\score {
  \new Staff \violinTwoMusic
  \layout { }
}
