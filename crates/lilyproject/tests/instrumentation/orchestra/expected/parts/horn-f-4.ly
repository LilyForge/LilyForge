\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/horn-f.ily"

\header {
  title = "Orchestra"
  instrument = "Horn in F 4"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff {
    \transposition f
    \hornFFourMusic
  }
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
