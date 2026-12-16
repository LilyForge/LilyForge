\version "2.24.0"

\header {
  title = "{{title}}"
  composer = "{{composer}}"
  tagline = ##f
}

\include "lib/flute.ily"
\include "lib/violin.ily"

\score {
  \new StaffGroup <<
    \new Staff = "flute" \with { instrumentName = "Flute" } \fluteMusic
    \new Staff = "violin" \with { instrumentName = "Violin" } \violinMusic
  >>
  \layout { }
}
