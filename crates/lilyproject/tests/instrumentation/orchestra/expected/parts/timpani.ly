\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/timpani.ily"

\header {
  title = "Orchestra"
  instrument = "Timpani"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff \timpaniMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
