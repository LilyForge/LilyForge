\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/tuba.ily"

\header {
  title = "Orchestra"
  instrument = "Tuba"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \tubaMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
