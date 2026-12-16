\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/bassoon.ily"

\header {
  title = "Orchestra"
  instrument = "Bassoon 2"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \bassoonTwoMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
