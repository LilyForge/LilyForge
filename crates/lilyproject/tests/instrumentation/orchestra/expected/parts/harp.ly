\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/harp.ily"

\header {
  title = "Orchestra"
  instrument = "Harp"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new PianoStaff <<
    \new Staff \harpUpperMusic
    \new Staff \harpLowerMusic
  >>
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
