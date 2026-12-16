\version "2.24.0"

\header {
  title = "{{title}}"
  subtitle = "Cello"
  composer = "{{composer}}"
  tagline = ##f
}

\include "../lib/music.ily"

\score {
  \new Staff \celloMusic
  \layout { }
}
