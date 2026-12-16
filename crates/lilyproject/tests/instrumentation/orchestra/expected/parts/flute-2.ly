\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/flute.ily"

\header {
  title = "Orchestra"
  instrument = "Flute 2"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \fluteTwoMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
