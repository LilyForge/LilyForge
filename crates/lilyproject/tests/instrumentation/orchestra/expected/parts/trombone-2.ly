\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/trombone.ily"

\header {
  title = "Orchestra"
  instrument = "Trombone 2"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \tromboneTwoMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
