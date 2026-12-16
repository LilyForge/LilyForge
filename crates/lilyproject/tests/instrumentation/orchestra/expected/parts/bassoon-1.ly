\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/bassoon.ily"

\header {
  title = "Orchestra"
  instrument = "Bassoon 1"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \bassoonOneMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
