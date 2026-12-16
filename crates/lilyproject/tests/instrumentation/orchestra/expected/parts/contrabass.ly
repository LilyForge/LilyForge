\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/contrabass.ily"

\header {
  title = "Orchestra"
  instrument = "Contrabass"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff {
    \transposition c
    \contrabassMusic
  }
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
