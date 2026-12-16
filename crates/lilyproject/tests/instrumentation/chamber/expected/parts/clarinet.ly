\version "2.24.0"
\language "italiano"

\include "../style/house-style.ily"

\include "../music.ily"

\header {
  title = "Trio \"La Quaglia\""
  composer = "A. Composer"
  instrument = "Clarinet in A, doubling Clarinet in B♭"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
}

\score {
  \new Staff {
    \transposition la
    \clarinetMusic
  }
  \layout { }
}
