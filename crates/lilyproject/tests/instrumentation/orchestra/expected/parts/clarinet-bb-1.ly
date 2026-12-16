\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/clarinet-bb.ily"

\header {
  title = "Orchestra"
  instrument = "Clarinet in B♭ 1"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff {
    \transposition bes
    \clarinetBbOneMusic
  }
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
