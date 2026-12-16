\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/violin-2.ily"

\header {
  title = "Orchestra"
  instrument = "Violin II"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \violinTwoMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
