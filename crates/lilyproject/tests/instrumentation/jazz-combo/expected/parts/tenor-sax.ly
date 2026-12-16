\version "2.24.0"
\language "nederlands"

\include "../music.ily"

\header {
  title = "Tune"
  instrument = "Tenor Saxophone"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff {
    \transposition bes,
    \tenorSaxMusic
  }
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
