\version "2.24.0"

\include "lib/music.ily"

\score {
  \new StaffGroup <<
    \new Staff \violinMusic
    \new Staff \violaMusic
    \new Staff \celloMusic
  >>
  \layout { }
}
