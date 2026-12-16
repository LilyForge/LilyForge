\version "2.24.0"
\language "nederlands"

\include "../music.ily"

\header {
  title = "Tune"
  instrument = "Guitar"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new StaffGroup <<
    \new Staff {
      \clef "treble_8"
      \guitarMusic
    }
    \new TabStaff \with {
      stringTunings = #guitar-tuning
      \remove Staff_performer
    } \guitarMusic
  >>
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
