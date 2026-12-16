\version "2.24.0"
\language "nederlands"

\include "../music/global.ily"
\include "../music/violin-1.ily"

\header {
  title = "Orchestra"
  instrument = "Violin I"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new StaffGroup \with {
    systemStartDelimiter = #'SystemStartSquare
  } <<
    \new Staff \violinOneMusic
    \new Staff \with {
      \RemoveAllEmptyStaves
    } \violinOneDivisiAMusic
    \new Staff \with {
      \RemoveAllEmptyStaves
    } \violinOneDivisiBMusic
  >>
  \layout {
    \context {
      \Score
      skipBars = ##t
    }
  }
}
