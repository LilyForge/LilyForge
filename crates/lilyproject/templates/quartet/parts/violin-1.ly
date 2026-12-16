\version "2.24.0"

\header {
  title = "{{title}}"
  subtitle = "Violin I"
  composer = "{{composer}}"
  tagline = ##f
}

\include "../lib/music.ily"

\score {
  \new Staff \violinOneMusic
  \layout { }
}
