\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/percussion.ily"

\header {
  title = "Orchestra"
  instrument = "Percussion"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new DrumStaff \percussionMusic
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
