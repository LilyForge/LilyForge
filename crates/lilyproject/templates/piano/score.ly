\version "2.24.0"

\header {
  title = "{{title}}"
  composer = "{{composer}}"
  tagline = ##f
}

upper = \relative c'' {
  \clef treble
  \time 4/4
  <c e g>4 <d f a> <e g c> <f a c> |
}

lower = \relative c {
  \clef bass
  \time 4/4
  c4\sustainOn d e f\sustainOff |
}

\score {
  \new PianoStaff <<
    \new Staff = "upper" \upper
    \new Staff = "lower" \lower
  >>
  \layout { }
}
