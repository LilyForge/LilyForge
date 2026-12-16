\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/oboe.ily"

\header {
  title = "Orchestra"
  instrument = "Oboe 1"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \oboeOneMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
