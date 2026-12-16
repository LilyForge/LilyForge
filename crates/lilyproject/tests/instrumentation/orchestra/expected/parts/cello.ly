\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/cello.ily"

\header {
  title = "Orchestra"
  instrument = "Cello"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \celloMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
