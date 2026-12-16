\version "2.24.0"
\language "nederlands"

\include "../music.ily"

\header {
  title = "Tune"
  instrument = "Trumpet in B♭"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff {
    \transposition bes
    \trumpetBbMusic
  }
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
