\version "2.24.0"

\header {
  title = "{{title}}"
  composer = "{{composer}}"
  tagline = ##f
}

\include "lib/music.ily"

\score {
  \new StaffGroup <<
    \new Staff = "violin-1" \with { instrumentName = "Violin I" } \violinOneMusic
    \new Staff = "violin-2" \with { instrumentName = "Violin II" } \violinTwoMusic
    \new Staff = "viola" \with { instrumentName = "Viola" } \violaMusic
    \new Staff = "cello" \with { instrumentName = "Cello" } \celloMusic
  >>
  \layout { }
}
