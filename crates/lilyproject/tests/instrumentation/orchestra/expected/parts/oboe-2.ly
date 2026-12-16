\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/oboe.ily"

\header {
  title = "Orchestra"
  instrument = "Oboe 2"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \oboeTwoMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
