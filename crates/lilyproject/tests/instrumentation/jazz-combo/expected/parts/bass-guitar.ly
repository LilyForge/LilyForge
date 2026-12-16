\version "2.24.0"
\language "nederlands"

\include "../music.ily"

\header {
  title = "Tune"
  instrument = "Bass Guitar"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new StaffGroup <<
    \new Staff {
      \clef "bass_8"
      \bassGuitarMusic
    }
    \new TabStaff \with {
      stringTunings = #bass-tuning
      \remove Staff_performer
    } \bassGuitarMusic
  >>
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
