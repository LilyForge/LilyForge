\version "2.24.0"
\language "nederlands"

\include "../music.ily"

\header {
  title = "Tune"
  instrument = "Drums"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new DrumStaff \drumsMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
