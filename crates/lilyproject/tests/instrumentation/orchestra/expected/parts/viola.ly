\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/viola.ily"

\header {
  title = "Orchestra"
  instrument = "Viola"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \violaMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
