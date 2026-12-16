\version "2.24.0"

\header {
  title = "{{title}}"
  composer = "{{composer}}"
  tagline = ##f
}

harmony = \chordmode {
  \time 4/4
  c1 f g c
}

melody = \relative c' {
  \clef treble
  \time 4/4
  c4 d e f |
}

words = \lyricmode {
  One two three four
}

\score {
  <<
    \new ChordNames \harmony
    \new Voice = "melody" \melody
    \new Lyrics \lyricsto "melody" \words
  >>
  \layout { }
}
