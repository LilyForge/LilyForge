\version "2.24.0"

\header {
  title = "{{title}}"
  subtitle = "Viola"
  composer = "{{composer}}"
  tagline = ##f
}

\include "../lib/music.ily"

\score {
  \new Staff \violaMusic
  \layout { }
}
