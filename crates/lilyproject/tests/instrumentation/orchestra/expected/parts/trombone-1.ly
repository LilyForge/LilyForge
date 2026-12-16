\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/trombone.ily"

\header {
  title = "Orchestra"
  instrument = "Trombone 1"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \tromboneOneMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
