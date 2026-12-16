\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/trumpet-bb.ily"

\header {
  title = "Orchestra"
  instrument = "Trumpet in B♭ 1"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff {
    \transposition bes
    \trumpetBbOneMusic
  }
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
